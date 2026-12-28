//! A paper-backed proof. Keep a border around the view for panning.
//! Only the current drawing lives on the GPU.
use super::*;
use egui::{
    Color32, ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use sue_wm::{
    icons::{self, Icon},
    ui::{Space, TextRole},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    ink: EntityId,
    time: sue_core::Time,
    revision: u64,
    original: bool,
    analyzed: bool,
    ready: bool,
}

/// Source edges in pixels. Sampling cells always start on the same grid
/// so a contour keeps its coverage as a pan crosses a texture boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Crop {
    bounds: [u32; 4],
    step: u32,
}

impl Crop {
    fn for_view(
        size: [u32; 2],
        visible: Rect,
        physical_scale: f32,
        max_side: usize,
        old: Option<Self>,
    ) -> Self {
        let limit = max_side.clamp(1, 1536) as u32;
        // One sample per physical pixel or finer. Keep native samples
        // when magnifying and reserve pan room near the device limit.
        let desired = (physical_scale.recip().floor() as u32).clamp(1, size[0].max(size[1]));
        let fit = |side: u32, span: f32| {
            let whole = side.div_ceil(limit);
            if limit <= 32 {
                return whole;
            }
            whole.min((span.round() as u32).div_ceil(limit - 32))
        };
        let step = desired
            .max(fit(size[0], visible.width()))
            .max(fit(size[1], visible.height()));
        let [left, top, right, bottom] = [
            visible.min.x.floor() as u32,
            visible.min.y.floor() as u32,
            visible.max.x.ceil() as u32,
            visible.max.y.ceil() as u32,
        ];
        if let Some(prev) = old
            && prev.step == step
        {
            let [x, y, r, b] = prev.bounds;
            // A one-texel guard supplies both neighbors of a linear sample.
            if x <= left.saturating_sub(step)
                && y <= top.saturating_sub(step)
                && r >= right.saturating_add(step).min(size[0])
                && b >= bottom.saturating_add(step).min(size[1])
                && prev.dimensions().iter().all(|&n| n <= limit as usize)
            {
                return prev;
            }
        }
        // Add one eighth of a viewport on each side. Near an image edge
        // spend the spare margin on the side that can still scroll.
        let pad = |min: u32, max: u32, side: u32| {
            let first = min / step;
            let count = max.div_ceil(step) - first;
            let grid = side.div_ceil(step);
            let width = (count + 2 * count.div_ceil(8).clamp(2, 128))
                .min(grid)
                .min(limit);
            let start = first.saturating_sub((width - count) / 2).min(grid - width);
            (start * step, ((start + width) * step).min(side))
        };
        let (x, r) = pad(left, right, size[0]);
        let (y, b) = pad(top, bottom, size[1]);
        Self {
            bounds: [x, y, r, b],
            step,
        }
    }

    fn dimensions(self) -> [usize; 2] {
        let [x, y, r, b] = self.bounds;
        [
            (r - x).div_ceil(self.step) as usize,
            (b - y).div_ceil(self.step) as usize,
        ]
    }

    fn uv(self, visible: Rect) -> Rect {
        let [x, y, _, _] = self.bounds;
        let [w, h] = self.dimensions();
        // The last sample may represent only part of a cell. Clip the
        // unused fraction instead of stretching the entire proof.
        let units = vec2(w as f32, h as f32) * self.step as f32;
        let at = |p: Pos2| ((p - pos2(x as f32, y as f32)) / units).to_pos2();
        Rect::from_min_max(at(visible.min), at(visible.max))
    }
}

#[derive(Clone)]
pub(super) struct View {
    zoom: f32,
    pan: Vec2,
    focus: Option<[f32; 2]>,
    drag: Option<(u32, Pos2)>,
    pub(super) sweep: sweep::Trail,
    cache: Option<(Key, Crop, TextureHandle)>,
}

impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: Vec2::ZERO,
            focus: None,
            drag: None,
            sweep: sweep::Trail::default(),
            cache: None,
        }
    }
}

impl View {
    pub(super) fn zoom(&mut self, factor: f32) {
        let previous = self.zoom;
        self.zoom = (self.zoom * factor).clamp(1., 48.);
        self.pan *= self.zoom / previous;
    }
    pub(super) fn locate(&mut self, point: [f32; 2]) {
        self.focus = Some(point);
    }
    // Apply only on an explicit review jump, once this layout's proof
    // size is known. Panning or fitting afterwards remains under the pen.
    fn reveal(&mut self, size: Vec2, fit: f32, pixel: f32) {
        if let Some([x, y]) = self.focus.take() {
            self.zoom = self.zoom.max(pixel / fit).clamp(1., 48.);
            self.pan = (size * 0.5 - vec2(x, y)) * (fit * self.zoom);
        }
    }
    pub(super) fn invalidate(&mut self) {
        self.focus = None;
        self.cache = None;
        self.drag = None;
        self.sweep.cancel();
    }
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
}

// Alpha-composite a straight pixel on a flat paper proof. Keeping
// ink on top matches the masked layers that will be created.
fn over(under: [u8; 3], rgba: [u8; 4]) -> [u8; 3] {
    if rgba[3] == 0 {
        return under;
    }
    if let [r, g, b, 255] = rgba {
        return [r, g, b];
    }
    let a = u32::from(rgba[3]);
    std::array::from_fn(|i| {
        ((u32::from(rgba[i]) * a + u32::from(under[i]) * (255 - a) + 127) / 255) as u8
    })
}

fn image(
    arena: &Arena,
    key: Key,
    crop: Crop,
    drawing: &pins::Drawing,
    pins: &Pins,
) -> Option<ColorImage> {
    let source = crate::doc::raster(arena, key.ink)?;
    let pixels = source.bytes()?.as_chunks::<4>().0;
    let [left, top, right, bottom] = crop.bounds;
    let mut runs = Vec::new();
    if !key.original {
        // The tracker emits spans in scanline order. Skip straight to this
        // crop and keep one borrowed cursor per resolved color.
        for hit in &drawing.hits {
            if hit.spans.is_empty() || hit.problem.is_some() {
                continue;
            }
            let pin = pins.get(hit.id)?;
            if pin.exclude {
                continue;
            }
            let first = hit.spans.partition_point(|s| s[0] < top);
            runs.push((
                &hit.spans[first..],
                over([255; 3], pin.rgba_at(arena, key.time)),
            ));
        }
    }
    let [width, height] = crop.dimensions();
    let step = crop.step as usize;
    let stride = source.width() as usize;
    let mut paper = vec![[255u8; 3]; (right - left) as usize];
    let mut sums = if step > 1 {
        vec![[0_u64; 3]; width]
    } else {
        Vec::new()
    };
    let mut out = Vec::with_capacity(width * height);
    // Composite before reducing, so a narrow fill contributes its true
    // coverage and a one-pixel ink line can never fall between samples.
    // Keep only one source row and one row of accumulators in addition
    // to the final texture.
    for y in top..bottom {
        if !runs.is_empty() {
            paper.fill([255; 3]);
            for (spans, color) in &mut runs {
                while let Some((&[row, start, end], rest)) = spans.split_first()
                    && row == y
                {
                    if start < right && end > left {
                        let a = (start.max(left) - left) as usize;
                        let b = (end.min(right) - left) as usize;
                        paper[a..b].fill(*color);
                    }
                    *spans = rest;
                }
            }
        }
        let from = y as usize * stride + left as usize;
        let row = pixels.get(from..from + paper.len())?;
        if step == 1 {
            out.extend(row.iter().zip(&paper).map(|(&ink, &base)| {
                let [r, g, b] = over(base, ink);
                Color32::from_rgb(r, g, b)
            }));
            continue;
        }
        for ((ink, base), sum) in row.chunks(step).zip(paper.chunks(step)).zip(&mut sums) {
            for (&sample, &flat) in ink.iter().zip(base) {
                let rgb = over(flat, sample);
                for (acc, c) in sum.iter_mut().zip(rgb) {
                    *acc += u64::from(c);
                }
            }
        }
        let rows = (y - top) as usize % step + 1;
        if rows == step || y + 1 == bottom {
            for (sum, chunk) in sums.iter_mut().zip(paper.chunks(step)) {
                let n = (rows * chunk.len()) as u64;
                let [r, g, b] = sum.map(|s| ((s + n / 2) / n) as u8);
                out.push(Color32::from_rgb(r, g, b));
                *sum = [0; 3];
            }
        }
    }
    Some(ColorImage::new([width, height], out))
}

impl Review {
    pub(super) fn preview(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, height: f32) {
        let drawing = &self.run.drawings()[self.current];
        let Some(source) = crate::doc::raster(arena, drawing.ink) else {
            self.view.invalidate();
            return;
        };
        let size = vec2(source.width() as f32, source.height() as f32);
        let min_width = theme.space(Space::P48) + theme.space(Space::P24);
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(min_width), height),
            Sense::click_and_drag(),
        );
        let fit = (rect.width() / size.x).min(rect.height() / size.y);
        let view = &mut self.view;
        view.reveal(size, fit, theme.space(Space::P4));
        if response.hovered() && !view.sweep.active() {
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = if pinch != 1. {
                pinch
            } else {
                (wheel * 0.006).exp()
            };
            if (factor - 1.).abs() > 0.001 {
                let p = response.hover_pos().unwrap_or(rect.center()) - rect.center();
                let previous = view.zoom;
                view.zoom(factor);
                view.pan += p * (1. - view.zoom / previous);
            }
        }
        let scale = fit * view.zoom;
        let limit = (size * scale - rect.size()).max(Vec2::ZERO) * 0.5;
        view.pan = view.pan.clamp(-limit, limit);
        let area = Rect::from_center_size(rect.center() + view.pan, size * scale);
        let visible = area.intersect(rect);
        if !visible.is_positive() {
            view.invalidate();
            return;
        }
        let to_pixel = |p: Pos2| (p - area.min) / scale;
        let window = Rect::from_min_max(
            to_pixel(visible.min).max(Vec2::ZERO).to_pos2(),
            to_pixel(visible.max).min(size).to_pos2(),
        );
        let Some(sequence) = anim::timeline(arena, self.page) else {
            return;
        };
        let key = Key {
            ink: drawing.ink,
            time: sue_core::Time::from_frames(i64::from(drawing.frame), sequence.rate),
            revision: arena.revision(),
            original: self.original,
            analyzed: !self.original && self.current < self.run.processed(),
            ready: !self.original && self.run.ready(),
        };
        let resident = view
            .cache
            .as_ref()
            .filter(|(old, _, _)| *old == key)
            .map(|(_, crop, _)| *crop);
        let crop = Crop::for_view(
            [source.width(), source.height()],
            window,
            scale * ui.ctx().pixels_per_point(),
            ui.input(|i| i.max_texture_side),
            resident,
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme.control_radius, theme.void);
        if resident != Some(crop) {
            view.cache = image(arena, key, crop, drawing, self.run.pins()).map(|pixels| {
                (
                    key,
                    crop,
                    ui.ctx()
                        .load_texture("animation-color-pins", pixels, TextureOptions::LINEAR),
                )
            });
        }
        if let Some((_, _, handle)) = &view.cache {
            painter.image(
                handle.id(),
                visible,
                crop.uv(window),
                crate::panels::run_button::UNTINTED,
            );
        }
        if self.original {
            if response.dragged() && view.zoom > 1. {
                view.pan += response.drag_delta();
                ui.ctx().request_repaint();
            }
            view.drag = None;
            view.sweep.cancel();
            return;
        }
        let cursor = response.interact_pointer_pos();
        let pick = if response.drag_started() {
            ui.input(|i| i.pointer.press_origin()).or(cursor)
        } else {
            cursor
        };
        let mut nearest = None;
        let mut distance = theme.space(if ui.input(|i| i.any_touches()) {
            Space::P16
        } else {
            Space::P8
        }) + theme.border_width;
        for pin in &self.run.pins().pins {
            let direct = pin.marks.iter().find(|p| p.ink == drawing.ink);
            let hit = drawing.hits.iter().find(|h| h.id == pin.id);
            let Some([x, y]) = direct.map(|m| m.at).or_else(|| hit.map(|h| [h.x, h.y])) else {
                continue;
            };
            let mut p = area.min + vec2(x, y) * scale;
            if let Some((id, point)) = view.drag
                && id == pin.id
            {
                p = point;
            }
            if !rect.contains(p) {
                continue;
            }
            if let Some(point) = pick
                && p.distance(point) < distance
            {
                nearest = Some(pin.id);
                distance = p.distance(point);
            }
            let active = Some(pin.id) == self.selected;
            let radius = theme.space(Space::P8);
            let [r, g, b, _] = pin.rgba_at(arena, key.time);
            let color = Color32::from_rgb(r, g, b);
            let stroke = Stroke::new(theme.border_width, theme.text);
            // A solid badge can cover the entire gap on a small reflection.
            let opening = hit.is_some_and(|h| h.open_outline_id == Some(pin.id));
            painter.circle(
                p,
                radius,
                if opening {
                    Color32::TRANSPARENT
                } else if pin.exclude {
                    theme.void
                } else {
                    color
                },
                stroke,
            );
            painter.circle_stroke(
                p,
                radius + stroke.width,
                Stroke::new(stroke.width, theme.void),
            );
            if active {
                painter.circle_stroke(p, radius + theme.space(Space::P4), theme.focus_stroke());
            }
            if opening {
                continue;
            }
            let problem = hit.is_some_and(|h| h.problem.is_some());
            let bg = if pin.exclude { theme.void } else { color };
            let contrast = |ink| sue_wm::ui::contrast(ink, bg);
            let fg = if contrast(theme.text) >= contrast(theme.void) {
                theme.text
            } else {
                theme.void
            };
            if pin.exclude && !problem {
                let icon = Rect::from_center_size(p, Vec2::splat(theme.space(Space::P16)));
                icons::paint(&painter, icon, Icon::Close, fg);
                continue;
            }
            let symbol = if problem {
                "!".to_owned()
            } else {
                pin.id.to_string()
            };
            painter.text(
                p,
                egui::Align2::CENTER_CENTER,
                symbol,
                theme.text_font(TextRole::Caption),
                fg,
            );
        }
        if self.tool == Tool::Sweep && !response.clicked() {
            view.drag = None;
            if let Some(points) = view.sweep.drag(ui, &response, area, theme) {
                let path: Vec<_> = points
                    .into_iter()
                    .map(|p| {
                        let v = to_pixel(p);
                        [v.x, v.y]
                    })
                    .collect();
                self.add_sweep(arena, &path);
                ui.ctx().request_repaint();
            }
            return;
        }
        view.sweep.cancel();
        if response.drag_started()
            && self.tool != Tool::Pan
            && let Some(id) = nearest
            && let Some(at) = cursor
        {
            view.drag = Some((id, at));
        }
        if response.dragged() {
            if let Some((_, at)) = &mut view.drag
                && let Some(cursor) = cursor
            {
                *at = cursor;
            } else if view.zoom > 1. {
                view.pan += response.drag_delta();
            }
            ui.ctx().request_repaint();
        }
        let to_mark = |p: Pos2| {
            let v = to_pixel(p).clamp(Vec2::ZERO, vec2(size.x.next_down(), size.y.next_down()));
            [v.x, v.y]
        };
        if response.drag_stopped()
            && let Some((id, at)) = view.drag.take()
        {
            if visible.contains(at) {
                self.select(arena, Some(id));
                self.place(Some(id), to_mark(at));
            }
        } else if response.clicked()
            && let Some(at) = cursor
            && visible.contains(at)
            && self.tool != Tool::Pan
        {
            if self.tool == Tool::Move && self.selected.is_some() {
                self.place(self.selected, to_mark(at));
            } else if let Some(id) = nearest {
                self.select(arena, Some(id));
                self.tool = Tool::Move;
            } else if self.tool != Tool::Sweep || self.run.pins().pins.len() < pins::MAX_PINS {
                self.place(None, to_mark(at));
            }
        }
    }
}
