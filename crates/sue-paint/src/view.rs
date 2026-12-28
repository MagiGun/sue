//! How a picture sits in its canvas view: zoom, scroll, rotation and flips.
//! The view maps picture pixels to screen points and back, so pointer
//! input lands on the right pixel however the view is turned.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

mod mapping;
pub use mapping::CanvasInput;

/// Zoom limits (1.0 is 100%).
pub const ZOOM_RANGE: (f32, f32) = (0.01, 64.0);

/// One picture's view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Screen points per picture pixel.
    pub zoom: f32,
    /// Offset of the picture's center from the viewport's center, in points.
    pub pan: Vec2,
    /// Clockwise rotation in degrees.
    pub rotation: f32,
    /// Mirrored left to right.
    pub flip_h: bool,
    /// Mirrored top to bottom.
    pub flip_v: bool,
    /// `false` until the view is first fitted to its viewport.
    pub fitted: bool,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan: Vec2::ZERO,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            fitted: false,
        }
    }
}

fn rotate(v: Vec2, degrees: f32) -> Vec2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    vec2(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

impl View {
    fn screen_delta(&self, mut v: Vec2) -> Vec2 {
        if self.flip_h {
            v.x = -v.x;
        }
        if self.flip_v {
            v.y = -v.y;
        }
        rotate(v * self.zoom, self.rotation)
    }

    /// The screen point of picture pixel coordinates `p`.
    #[must_use]
    pub fn to_screen(&self, viewport: Rect, size: [u32; 2], p: Pos2) -> Pos2 {
        let v = p - pos2(size[0] as f32 / 2.0, size[1] as f32 / 2.0);
        viewport.center() + self.pan + self.screen_delta(v)
    }

    /// The picture coordinates under screen point `s`.
    #[must_use]
    pub fn to_picture(&self, viewport: Rect, size: [u32; 2], s: Pos2) -> Pos2 {
        let mut v = rotate(s - viewport.center() - self.pan, -self.rotation) / self.zoom;
        if self.flip_h {
            v.x = -v.x;
        }
        if self.flip_v {
            v.y = -v.y;
        }
        pos2(size[0] as f32 / 2.0, size[1] as f32 / 2.0) + v
    }

    /// The picture's corners on screen: top left, top right, bottom right,
    /// bottom left (of the unflipped picture).
    #[must_use]
    pub fn corners(&self, viewport: Rect, size: [u32; 2]) -> [Pos2; 4] {
        let (w, h) = (size[0] as f32, size[1] as f32);
        [pos2(0.0, 0.0), pos2(w, 0.0), pos2(w, h), pos2(0.0, h)]
            .map(|corner| self.to_screen(viewport, size, corner))
    }

    /// The zoom that shows the whole picture with a margin.
    #[must_use]
    pub fn fit_zoom(viewport: Rect, size: [u32; 2]) -> f32 {
        // A fixed 24-point margin wastes a quarter of a short phone
        // viewport. Keep the desktop margin, shrink it on smaller views.
        let margin = (viewport.width().min(viewport.height()) * 0.09).clamp(12., 48.);
        let room = (viewport.size() - Vec2::splat(margin)).max(vec2(16.0, 16.0));
        (room.x / size[0].max(1) as f32)
            .min(room.y / size[1].max(1) as f32)
            .clamp(ZOOM_RANGE.0, ZOOM_RANGE.1)
    }

    /// Shows the whole picture, centered and unrotated.
    pub fn fit(&mut self, viewport: Rect, size: [u32; 2]) {
        self.zoom = Self::fit_zoom(viewport, size);
        self.pan = Vec2::ZERO;
        self.rotation = 0.0;
        self.fitted = true;
    }

    /// A phone rotation or a layout change keeps the whole page in
    /// view only when it was previously fitted. An intentional camera
    /// position (including an off-center pan) survives unchanged.
    pub(crate) fn refit_if_needed(&mut self, old: Vec2, viewport: Rect, size: [u32; 2]) {
        if self.fitted
            && (old - viewport.size()).length_sq() > 0.25
            && self.pan.length_sq() < 0.01
            && self.rotation.abs() < 0.001
        {
            let zoom = Self::fit_zoom(Rect::from_min_size(Pos2::ZERO, old), size);
            if (self.zoom - zoom).abs() < zoom * 0.001 {
                self.fit(viewport, size);
            }
        }
    }

    /// Zooms by `factor`, keeping the pixel under `anchor` in place.
    pub fn zoom_at(&mut self, viewport: Rect, size: [u32; 2], anchor: Pos2, factor: f32) {
        self.set_zoom_at(viewport, size, anchor, self.zoom * factor);
    }

    /// Sets the zoom, keeping the pixel under `anchor` in place.
    pub fn set_zoom_at(&mut self, viewport: Rect, size: [u32; 2], anchor: Pos2, zoom: f32) {
        let under = self.to_picture(viewport, size, anchor);
        self.zoom = zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let moved = self.to_screen(viewport, size, under);
        self.pan += anchor - moved;
    }

    /// Turns the view by `degrees` around the viewport's center.
    pub fn rotate_by(&mut self, viewport: Rect, size: [u32; 2], degrees: f32) {
        self.set_rotation(viewport, size, self.rotation + degrees);
    }

    /// Sets the rotation, keeping the pixel at the viewport's center there.
    pub fn set_rotation(&mut self, viewport: Rect, size: [u32; 2], degrees: f32) {
        self.set_rotation_at(viewport, size, viewport.center(), degrees);
    }

    /// Rotate around the fingers' midpoint, preserving the artwork under it.
    pub(crate) fn set_rotation_at(
        &mut self,
        viewport: Rect,
        size: [u32; 2],
        center: Pos2,
        degrees: f32,
    ) {
        let under = self.to_picture(viewport, size, center);
        let mut turned = (degrees + 180.0).rem_euclid(360.0) - 180.0;
        if (turned + 180.0).abs() < 1e-3 {
            turned = 180.0;
        }
        self.rotation = turned;
        let moved = self.to_screen(viewport, size, under);
        self.pan += center - moved;
    }

    /// Mirrors the view, keeping the pixel at the viewport's center there.
    pub fn flip(&mut self, viewport: Rect, size: [u32; 2], horizontal: bool) {
        let center = viewport.center();
        let under = self.to_picture(viewport, size, center);
        if horizontal {
            self.flip_h = !self.flip_h;
        } else {
            self.flip_v = !self.flip_v;
        }
        let moved = self.to_screen(viewport, size, under);
        self.pan += center - moved;
    }

    /// The view `t` (0 to 1) of the way from this one to `to`: zoom on a
    /// log scale, scroll and rotation (the short way round) in a line.
    #[must_use]
    pub fn blend(&self, to: &Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let turn = (to.rotation - self.rotation + 180.0).rem_euclid(360.0) - 180.0;
        let zoom = (self.zoom.ln() + (to.zoom.ln() - self.zoom.ln()) * t).exp();
        Self {
            zoom,
            pan: self.pan + (to.pan - self.pan) * t,
            rotation: self.rotation + turn * t,
            flip_h: if t < 0.5 { self.flip_h } else { to.flip_h },
            flip_v: if t < 0.5 { self.flip_v } else { to.flip_v },
            fitted: true,
        }
    }

    /// Scrolls so picture point `p` sits at the viewport's center.
    pub fn center_on(&mut self, viewport: Rect, size: [u32; 2], p: Pos2) {
        let at = self.to_screen(viewport, size, p);
        self.pan += viewport.center() - at;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn viewport() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 600.0))
    }

    #[test]
    fn screen_and_picture_points_map_both_ways_however_turned() {
        let size = [400, 300];
        for (rotation, flip_h, flip_v) in [
            (0.0, false, false),
            (37.0, true, false),
            (-90.0, true, true),
        ] {
            let view = View {
                zoom: 1.7,
                pan: vec2(13.0, -40.0),
                rotation,
                flip_h,
                flip_v,
                fitted: true,
            };
            for point in [pos2(0.0, 0.0), pos2(399.0, 12.5), pos2(200.0, 150.0)] {
                let screen = view.to_screen(viewport(), size, point);
                let back = view.to_picture(viewport(), size, screen);
                assert!(
                    (back - point).length() < 1e-3,
                    "{point:?} came back as {back:?}"
                );
            }
        }
    }

    #[test]
    fn rotation_fit_protects_custom_zoom_and_follows_the_phone_when_fitted() {
        let size = [1700, 2100];
        let portrait = Rect::from_min_size(pos2(0., 44.), vec2(390., 730.));
        let landscape = Rect::from_min_size(pos2(0., 60.), vec2(697., 204.));
        let mut view = View::default();
        view.fit(portrait, size);
        view.refit_if_needed(portrait.size(), landscape, size);
        assert!((view.zoom * size[1] as f32 - 185.64).abs() < 0.1);
        view.zoom_at(landscape, size, landscape.center(), 2.);
        let zoomed = view;
        view.refit_if_needed(landscape.size(), portrait, size);
        assert_eq!(view, zoomed);
        view.fit(portrait, size);
        view.pan = vec2(-25., 14.);
        let panned = view;
        view.refit_if_needed(portrait.size(), landscape, size);
        assert_eq!(view, panned);
    }

    #[test]
    fn studio_viewport_changes_keep_a_fitted_drawing_inside_every_layout() {
        let size = [960, 664];
        let mut view = View::default();
        let mut old = Rect::from_min_size(Pos2::ZERO, vec2(732., 778.));
        view.fit(old, size);
        for [w, h] in [
            [338., 740.],
            [792., 286.],
            [360., 584.],
            [648., 666.],
            [732., 778.],
        ] {
            let current = Rect::from_min_size(pos2(52., 52.), vec2(w, h));
            view.refit_if_needed(old.size(), current, size);
            assert!(
                view.corners(current, size)
                    .into_iter()
                    .all(|p| current.contains(p))
            );
            assert_eq!(view.zoom, View::fit_zoom(current, size));
            old = current;
        }
    }

    #[test]
    fn touch_zoom_and_turn_anchor_the_same_picture_point_while_dragging() {
        let size = [2600, 3200];
        let mut view = View::default();
        view.fit(viewport(), size);
        let anchor = pos2(263., 430.);
        let under = view.to_picture(viewport(), size, anchor);
        for offset in [vec2(50., -10.), vec2(5., 7.)] {
            let start = view.to_screen(viewport(), size, under);
            let center = start + offset;
            view.pan += offset;
            view.zoom_at(viewport(), size, center, 1.25);
            view.set_rotation_at(viewport(), size, center, view.rotation + 31.);
            assert!(view.to_screen(viewport(), size, under).distance(center) < 0.01);
        }
    }

    #[test]
    fn zooming_and_turning_keep_the_anchor_still() {
        let size = [1600, 1200];
        let mut view = View::default();
        view.fit(viewport(), size);
        assert!(view.zoom < 1.0);
        let picture_center = view.to_screen(viewport(), size, pos2(800.0, 600.0));
        assert!((picture_center - viewport().center()).length() < 1e-3);
        let anchor = pos2(300.0, 200.0);
        let under = view.to_picture(viewport(), size, anchor);
        view.zoom_at(viewport(), size, anchor, 3.0);
        let after = view.to_picture(viewport(), size, anchor);
        assert!((after - under).length() < 1e-2);
        let middle = view.to_picture(viewport(), size, viewport().center());
        view.rotate_by(viewport(), size, 45.0);
        view.flip(viewport(), size, true);
        let still = view.to_picture(viewport(), size, viewport().center());
        assert!((still - middle).length() < 1e-2);
        view.set_rotation(viewport(), size, 200.0);
        assert!(
            (view.rotation + 160.0).abs() < 1e-3,
            "wrapped into -180..180"
        );
        view.zoom_at(viewport(), size, anchor, 1e6);
        assert_eq!(view.zoom, ZOOM_RANGE.1);
    }

    #[test]
    fn views_blend_smoothly_from_one_to_another() {
        let from = View {
            zoom: 0.5,
            pan: vec2(100.0, 0.0),
            rotation: 170.0,
            ..View::default()
        };
        let to = View {
            zoom: 2.0,
            rotation: -170.0,
            ..View::default()
        };
        assert_eq!(from.blend(&to, 0.0).zoom, 0.5);
        assert!(
            (from.blend(&to, 0.5).zoom - 1.0).abs() < 1e-5,
            "halfway on a log scale"
        );
        assert_eq!(from.blend(&to, 0.5).pan, vec2(50.0, 0.0));
        let turned = from.blend(&to, 0.5).rotation;
        assert!(
            (turned - 180.0).abs() < 1e-3,
            "the short way round: {turned}"
        );
        assert_eq!(from.blend(&to, 1.0).zoom, 2.0);
    }
}
