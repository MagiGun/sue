//! Aim a distant light on a reduced copy. Hue and strength are applied
//! in the same order as the clipped shadow layer.
use egui::{ColorImage, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2, vec2};
use std::sync::Arc;
use sue_picture::shading::{self, Settings, layer::Prepared};
use sue_wm::{
    Theme,
    icons::{self, Icon},
    ui,
};

#[derive(Clone)]
pub(super) struct Card {
    input: Arc<Input>,
    original: bool,
    current: Option<(Settings, bool, TextureHandle)>,
}
struct Input {
    rgba: Vec<u8>,
    mask: Option<Vec<u8>>,
    shown: Vec<u8>,
    opacity: f32,
    shadow: Vec<u8>,
    size: [u32; 2],
    scale: f32,
}

impl Input {
    fn new(source: &Prepared) -> Self {
        let [w, h] = source.size();
        let scale = (288. / w.max(h) as f32).min(1.);
        let size = [w, h].map(|v| (v as f32 * scale).round().max(1.) as u32);
        let [width, height] = size;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let mut shown = Vec::with_capacity((width * height) as usize);
        let mut shadow = Vec::with_capacity((width * height) as usize);
        let mut mask = source
            .selection()
            .map(|_| Vec::with_capacity((width * height) as usize));
        let input = source.source().as_chunks::<4>().0;
        let from = |x: u32, side: u32, target: u32| {
            (u64::from(2 * x + 1) * u64::from(side) / u64::from(2 * target))
                .min(u64::from(side - 1)) as usize
        };
        for y in 0..height {
            let row = from(y, h, height) * w as usize;
            for x in 0..width {
                let at = row + from(x, w, width);
                rgba.extend_from_slice(&input[at]);
                let opacity = source.mask_at((at % w as usize) as u32, (at / w as usize) as u32);
                shown.push((opacity * f32::from(input[at][3])).round() as u8);
                shadow.push(
                    (255. * source.shadow_at((at % w as usize) as u32, (at / w as usize) as u32))
                        .round() as u8,
                );
                if let (Some(out), Some(sample)) = (&mut mask, source.selection()) {
                    out.push(sample[at]);
                }
            }
        }
        Self {
            rgba,
            shown,
            shadow,
            opacity: source.base_opacity(),
            mask,
            size,
            scale,
        }
    }
    fn image(&self, mut settings: Settings, original: bool) -> ColorImage {
        let mut bytes = self.rgba.clone();
        for (pixel, &alpha) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&self.shown) {
            pixel[3] = alpha;
        }
        settings.reach = (settings.reach * self.scale).max(1.);
        if !original
            && let Some(shadow) =
                shading::render(&self.rgba, self.size, self.mask.as_deref(), settings)
        {
            for ((dest, src), &existing) in bytes
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(shadow.as_chunks::<4>().0)
                .zip(&self.shadow)
            {
                let base = u32::from(dest[3]);
                if base == 0 {
                    continue;
                }
                // This is a clipped layer. The base supplies alpha once.
                let alpha = ((u32::from(src[3]) * 255 + base / 2) / base).min(255);
                let alpha = (alpha * u32::from(existing) + 127) / 255;
                for k in 0..3 {
                    let (under, over) = (u32::from(dest[k]), u32::from(src[k]));
                    dest[k] = if settings.ramp.is_some() {
                        ((under * (255 - alpha) + over * alpha + 127) / 255) as u8
                    } else {
                        let mix = 255 * 255 - alpha * (255 - over);
                        ((under * mix + 32512) / 65025) as u8
                    };
                }
            }
        }
        if self.opacity < 1.0 {
            for pixel in bytes.as_chunks_mut::<4>().0 {
                pixel[3] = (f32::from(pixel[3]) * self.opacity).round() as u8;
            }
        }
        ColorImage::from_rgba_unmultiplied(self.size.map(|i| i as usize), &bytes)
    }
}

fn aim(config: &mut Settings, vector: Vec2, snap: bool) {
    let radius = vector.length();
    if radius > 0.01 {
        let degrees = vector.angle().to_degrees();
        config.angle = (if snap {
            (degrees / 15.).round() * 15.
        } else {
            degrees
        })
        .rem_euclid(360.);
    }
    config.elevation = (1. - radius.min(1.)) * 90.;
}

impl Card {
    pub(super) fn new(source: &Prepared, variation: bool) -> Self {
        let mut input = Input::new(source);
        if variation {
            input.shadow.fill(255);
        }
        Self {
            input: Arc::new(input),
            original: false,
            current: None,
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, settings: &mut Settings, theme: &Theme) {
        let height = (ui.ctx().content_rect().height() * 0.28).clamp(100., 216.);
        let size = vec2(ui.available_width().max(80.), height);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let radius = (rect.width().min(rect.height()) * 0.5 - 14.).max(8.);
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            aim(
                settings,
                (pos - rect.center()) / radius,
                ui.input(|i| i.modifiers.shift),
            );
            self.original = false;
        }
        if self
            .current
            .as_ref()
            .is_none_or(|(shown, original, _)| *shown != *settings || *original != self.original)
        {
            let pixels = self.input.image(*settings, self.original);
            if let Some((shown, original, texture)) = &mut self.current {
                texture.set(pixels, TextureOptions::LINEAR);
                *original = self.original;
                *shown = *settings;
            } else {
                self.current = Some((
                    *settings,
                    self.original,
                    ui.ctx()
                        .load_texture("shade-preview", pixels, TextureOptions::LINEAR),
                ));
            }
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme.control_radius, theme.void);
        if let Some((_, _, texture)) = &self.current {
            let dims = texture.size_vec2();
            let fit = (rect.width() / dims.x).min(rect.height() / dims.y);
            let area = Rect::from_center_size(rect.center(), dims * fit);
            sue_wm::checker_fill(
                &painter,
                area,
                theme.radius(ui::Radius::Sm),
                theme.space(ui::Space::P8),
            );
            painter.image(
                texture.id(),
                area,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                crate::panels::run_button::UNTINTED,
            );
        }
        if !self.original {
            let offset = Vec2::angled(settings.angle.to_radians())
                * radius
                * (1. - settings.elevation / 90.);
            let sun = rect.center() + offset;
            // Both edges stay visible as the control crosses light and dark artwork.
            let ink = Stroke::new(theme.border_width, theme.text);
            if response.hovered() || response.dragged() {
                let outline = Stroke::new(ink.width + Theme::STRONG_STROKE, theme.void);
                for stroke in [outline, ink] {
                    painter.circle_stroke(rect.center(), radius, stroke);
                    painter.line_segment([rect.center(), sun], stroke);
                }
            }
            let side = ui::Density::of(ui).icon();
            let handle = side * 0.5 + theme.space(ui::Space::P2);
            painter.circle(sun, handle, theme.void, ink);
            icons::paint(
                &painter,
                Rect::from_center_size(sun, Vec2::splat(side)),
                Icon::Sun,
                theme.text,
            );
        }
        ui::tooltip(response, &ui::Tip::new(&tr!("shade-drag")), theme);
        if ui::checkbox("shade-original", &tr!("shade-original"), self.original)
            .show(ui, theme)
            .clicked()
        {
            self.original = !self.original;
            ui.ctx().request_repaint();
        }
        super::super::note(ui, &tr!("shade-tip"), theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;
    #[test]
    fn shade_preview_respects_the_mask_without_cutting_away_unselected_art() {
        let (mut arena, pic, id) = super::super::tests::example();
        let (mut make, _) =
            crate::doc::new_mask(&arena, id, |x, _| if x < 50 { 0. } else { 1. }).unwrap();
        sue_core::ReversibleTransaction::apply(&mut make, &mut arena).unwrap();
        let mut coverage = vec![0; 6400];
        for row in coverage.as_chunks_mut::<100>().0 {
            row[70..].fill(255);
        }
        let sel = sue_picture::select::Selection::from_mask(100, 64, coverage).unwrap();
        let prepared = shading::layer::prepare(&arena, pic, id, Some(&sel)).unwrap();
        let card = Input::new(&prepared);
        for original in [false, true] {
            let image = card.image(Settings::default(), original);
            assert_eq!(image.pixels[20 * 100 + 20].a(), 0);
            assert_eq!(image.pixels[20 * 100 + 60], Color32::from_rgb(237, 138, 76));
            assert_eq!(image.pixels[20 * 100 + 75].a(), 255);
        }
    }

    #[test]
    fn shade_dial_obeys_the_direction_and_elevation_at_extremes() {
        let mut config = Settings::default();
        aim(&mut config, vec2(0., -0.5), false);
        assert_eq!(config.angle, 270.);
        assert_eq!(config.elevation, 45.);
        aim(&mut config, vec2(-2., -2.1), true);
        assert_eq!(config.angle, 225.);
        assert_eq!(config.elevation, 0.);
        aim(&mut config, Vec2::ZERO, false);
        assert_eq!(config.angle, 225.);
        assert_eq!(config.elevation, 90.);
    }
}
