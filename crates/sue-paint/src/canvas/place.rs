//! A dropped image is a normal layer as soon as the file is read. Offer
//! its common edits right on the canvas. There is no second copy of the
//! image here and no pending import to commit before painting or saving.

use crate::studio::SuePaint;
use egui::{Align2, Id, Pos2, Rect, Ui, Vec2, pos2};
use sue_core::EntityId;
use sue_model::picture;
use sue_wm::icons::Icon;
use sue_wm::ui::{Elevation, Radius, Space, TextRole, Tip};
use sue_wm::{AppletContext, Theme};

#[derive(Debug, Clone, Copy)]
pub(super) struct Placed {
    picture: EntityId,
    layer: EntityId,
}

#[derive(Clone, Copy)]
enum Action {
    Scale,
    Fit,
    Mesh,
    Pins,
    Done,
}

impl SuePaint {
    /// No pointer (a file picker, or a system that sent only a file)
    /// means place the picture in the center of the canvas.
    pub(crate) fn placement_point(
        &self,
        cx: &AppletContext<'_>,
        pointer: Option<Pos2>,
        viewport: Rect,
    ) -> Option<Pos2> {
        let doc = self.doc()?;
        let [w, h] = picture::size(cx.world.arena.get_by_id(doc.picture).ok()?)?;
        Some(pointer.filter(|p| viewport.contains(*p)).map_or_else(
            || pos2(w as f32 * 0.5, h as f32 * 0.5),
            |at| doc.view.to_picture(viewport, [w, h], at),
        ))
    }

    /// If it fits, keep the image on the page even at a corner drop.
    /// Otherwise keep the full image and let it cover the page.
    pub(crate) fn image_offset(at: Pos2, page: [u32; 2], image: [u32; 2]) -> [i64; 2] {
        std::array::from_fn(|axis| {
            let difference = i64::from(page[axis]) - i64::from(image[axis]);
            let offset = (at[axis] - image[axis] as f32 * 0.5).round() as i64;
            offset.clamp(difference.min(0), difference.max(0))
        })
    }

    pub(crate) fn show_placed(&mut self, picture: EntityId, layer: EntityId) {
        self.chrome.placed = Some(Placed { picture, layer });
    }

    pub(crate) fn placed_here(&self, cx: &AppletContext<'_>) -> bool {
        self.chrome.placed.is_some_and(|p| {
            self.picture() == Some(p.picture)
                && self.layer() == Some(p.layer)
                && cx.world.arena.get_by_id(p.layer).is_ok()
                && self.doc().is_some_and(|doc| {
                    doc.selection.is_none() && !doc.mask_edit && doc.picked.is_empty()
                })
        })
    }

    pub(super) fn placement_ui(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        drop_hint(ui, viewport, false, theme);
        let Some(placed) = self.chrome.placed else {
            return;
        };
        if self.picture() != Some(placed.picture) {
            return;
        }
        if !self.placed_here(cx)
            || self.gesture.is_some()
            || self.transform.is_some()
            || self.warp.is_some()
            || (!self.touch_popup() && ui.input(|i| i.key_pressed(egui::Key::Escape)))
        {
            self.chrome.placed = None;
            return;
        }
        if self.dialog.is_some()
            || self.sheet.is_some()
            || viewport.width() < 120.
            || viewport.height() < 65.
        {
            return;
        }
        let action = if sue_wm::widgets::is_touch(ui.ctx()) {
            use crate::launchers::{Button, Slot, touch::Kind};
            let Some(band) = self.touch.actions.as_mut().filter(|b| b.is(Kind::Place)) else {
                return;
            };
            let items = [
                ("place.transform", Icon::Transform, tr!("transform")),
                ("place.fit", Icon::ZoomFit, tr!("fit")),
                ("place.mesh", Icon::ViewGrid, tr!("placed-mesh")),
                ("place.pins", Icon::Pin, tr!("placed-pins")),
                ("place.done", Icon::Close, tr!("placed-dismiss")),
            ]
            .map(|(key, icon, name)| Slot::Button(Button::own(key, icon, name)));
            match band.show(ui, &items, theme).as_deref() {
                Some("launcher.place.transform") => Some(Action::Scale),
                Some("launcher.place.fit") => Some(Action::Fit),
                Some("launcher.place.mesh") => Some(Action::Mesh),
                Some("launcher.place.pins") => Some(Action::Pins),
                Some("launcher.place.done") => Some(Action::Done),
                _ => None,
            }
        } else {
            bar(ui, viewport, placed.layer, theme)
        };
        let Some(action) = action else {
            return;
        };
        self.chrome.placed = None;
        match action {
            Action::Done => (),
            Action::Scale => self.run("edit.transform.scale", cx),
            Action::Mesh => self.run("edit.transform.mesh", cx),
            Action::Pins => self.run("edit.transform.puppet", cx),
            Action::Fit => {
                self.run("edit.transform.scale", cx);
                if let Some(session) = &mut self.transform {
                    let [x0, y0, x1, y1] = session.rect;
                    let [w, h] = size.map(|v| v as f32);
                    let scale = (w / (x1 - x0).max(1.)).min(h / (y1 - y0).max(1.));
                    session.scale = [scale; 2];
                    session.center = [w * 0.5, h * 0.5];
                    session.pivot_at = session.center;
                }
            }
        }
        ui.ctx().request_repaint();
    }
}

/// The platform may give a path, a MIME type, or only a final drop.
pub(super) fn drop_hint(ui: &Ui, viewport: Rect, tabs: bool, theme: &Theme) {
    let count = ui.input(|i| {
        if i.raw.hovered_files.is_empty()
            || i.pointer.hover_pos().is_some_and(|p| !viewport.contains(p))
            || (tabs && i.pointer.hover_pos().is_none())
        {
            return 0;
        }
        i.raw
            .hovered_files
            .iter()
            .filter(|file| {
                file.path.as_deref().is_some_and(crate::studio::opens)
                    || file.mime.starts_with("image/")
            })
            .count()
    });
    if count == 0 || viewport.width() < 80. || viewport.height() < 12. {
        return;
    }
    let painter = ui.painter().with_clip_rect(viewport);
    let rounded = theme.corner(Radius::Md);
    let label = if tabs {
        tr!("place-on-tab")
    } else if count == 1 {
        tr!("place-as-layer")
    } else {
        tr!("place-choose-layers")
    };
    let galley = painter.layout_no_wrap(label, theme.text_font(TextRole::BodyStrong), theme.text);
    let panel = Rect::from_center_size(
        viewport.center(),
        (galley.size() + egui::vec2(theme.space(Space::P24), theme.space(Space::P12)))
            .min(viewport.size()),
    );
    painter.rect_filled(
        viewport,
        egui::CornerRadius::ZERO,
        theme.selection.gamma_multiply(0.15),
    );
    painter.rect_stroke(
        viewport.shrink(2.),
        rounded,
        theme.focus_stroke(),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(panel, rounded, theme.surface(2));
    painter.galley(panel.center() - galley.size() * 0.5, galley, theme.text);
}

fn bar(ui: &Ui, viewport: Rect, layer: EntityId, theme: &Theme) -> Option<Action> {
    let gap = theme.space(Space::P4);
    let wide = viewport.width() >= 504.;
    let buttons = [
        (
            Action::Scale,
            Icon::Transform,
            tr!("transform"),
            tr!("placed-transform-hint"),
        ),
        (
            Action::Fit,
            Icon::ZoomFit,
            tr!("fit"),
            tr!("placed-fit-hint"),
        ),
        (
            Action::Mesh,
            Icon::ViewGrid,
            tr!("placed-mesh"),
            tr!("mesh-transformation"),
        ),
        (
            Action::Pins,
            Icon::Pin,
            tr!("placed-pins"),
            tr!("puppet-warp-2"),
        ),
        (
            Action::Done,
            Icon::Close,
            tr!("done"),
            tr!("placed-dismiss"),
        ),
    ];
    let mut clicked = None;
    let shown = egui::Area::new(Id::unique(("placed-image", layer)))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(viewport.center_top() + Vec2::Y * gap)
        .fade_in(false)
        .constrain_to(viewport)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(theme.surface(2))
                .stroke(theme.hairline())
                .corner_radius(theme.corner(Radius::Lg))
                .shadow(theme.elevation(Elevation::Raised))
                .inner_margin(egui::Margin::same(gap.round() as i8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(gap);
                        for (index, (action, icon, label, help)) in buttons.iter().enumerate() {
                            let key = ("place-action", index);
                            let response = if (wide && !matches!(action, Action::Done))
                                || (viewport.width() >= 340. && index == 0)
                            {
                                let button = sue_wm::ui::button(key, label).icon(*icon);
                                if index == 0 { button.primary() } else { button }.show(ui, theme)
                            } else {
                                sue_wm::ui::icon_button(key, *icon, label).show(ui, theme)
                            };
                            if sue_wm::ui::tooltip(response, &Tip::new(help), theme).clicked() {
                                clicked = Some(*action);
                            }
                        }
                    });
                });
        });
    crate::launchers::note(ui.ctx(), shown.response.rect);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placed_pictures_reach_the_nearest_full_edge_and_keep_oversize_pixels() {
        for (at, page, image, expected) in [
            ([1., 2.], [800, 600], [200, 80], [0, 0]),
            ([400., 300.], [800, 600], [200, 80], [300, 260]),
            ([900., 620.], [800, 600], [200, 80], [600, 520]),
            ([350., 300.], [800, 600], [1200, 900], [-250, -150]),
            ([-200., 990.], [800, 600], [1200, 900], [-400, 0]),
        ] {
            assert_eq!(SuePaint::image_offset(at.into(), page, image), expected);
        }
    }
}
