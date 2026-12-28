//! Inspect the proposed paint in its actual stacking order. This mode
//! is read-only. A tap on a foreground lock must not move a mark below it.

use super::*;
use egui::{ColorImage, Rect, Sense, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{self as wm, Space, TextRole};

#[derive(Clone)]
pub(super) struct Proof {
    frame: u32,
    displayed: Option<(u32, u32)>,
    playing: Option<(f64, u32)>,
    image: Option<TextureHandle>,
    zoom: f32,
    pan: Vec2,
}

impl Proof {
    pub(super) fn at(frame: u32) -> Self {
        Self {
            frame,
            displayed: None,
            playing: None,
            image: None,
            zoom: 1.,
            pan: Vec2::ZERO,
        }
    }

    // Use absolute playback time, just as the main timeline does. Keep
    // a single texture and skip late previews rather than queuing frames.
    fn advance(
        &mut self,
        now: f64,
        first: u32,
        last: u32,
        fps: f64,
    ) -> Option<std::time::Duration> {
        let (start, anchor) = self.playing?;
        let elapsed = (now - start).max(0.) * fps;
        let count = u64::from(last - first) + 1;
        let offset = (elapsed.floor() as u64 % count + u64::from(anchor - first)) % count;
        self.frame = first + offset as u32;
        Some(std::time::Duration::from_secs_f64(
            ((1. - elapsed.fract()) / fps).clamp(1. / 30., 1.),
        ))
    }

    fn transport(&mut self, ui: &mut Ui, theme: &Theme, first: u32, last: u32, rate: f64) -> bool {
        let fps = rate.clamp(1., 240.);
        let now = ui.input(|i| i.time);
        let mut frame = self.frame;
        let mut close = false;
        // Preserve full tap targets on narrow screens and keep the
        // transport in a single row when the window is wide enough.
        let narrow = ui.available_width() < theme.space(Space::P48) * 9.;
        ui.horizontal_wrapped(|ui| {
            let key = if self.playing.is_some() {
                tr!("board-pause")
            } else {
                tr!("play")
            };
            if wm::button("proof-play", &key)
                .enabled(last > first)
                .show(ui, theme)
                .clicked()
            {
                self.playing = if self.playing.is_some() {
                    None
                } else {
                    Some((now, frame))
                };
            }
            let action = |ui: &mut Ui, id: &'static str, label: &str, icon: Icon, enabled: bool| {
                if narrow {
                    wm::icon_button(id, icon, label)
                        .enabled(enabled)
                        .show(ui, theme)
                        .clicked()
                } else {
                    wm::button(id, label)
                        .enabled(enabled)
                        .show(ui, theme)
                        .clicked()
                }
            };
            if action(
                ui,
                "proof-prev",
                &tr!("color-pins-prev"),
                Icon::ArrowLeft,
                frame > first,
            ) {
                frame = frame.saturating_sub(1);
            }
            if action(
                ui,
                "proof-next",
                &tr!("color-pins-next"),
                Icon::ArrowRight,
                frame < last,
            ) {
                frame = frame.saturating_add(1);
            }
            let mut one = f64::from(frame) + 1.;
            let label = tr!("frame");
            note(ui, &label, theme);
            if wm::number_field("proof-frame", &mut one)
                .label(&label)
                .decimals(0)
                .range(f64::from(first) + 1. ..=f64::from(last) + 1.)
                .width(theme.space(Space::P48) + theme.space(Space::P16))
                .show(ui, theme)
                .changed()
            {
                frame = (one.round() as u32).saturating_sub(1).clamp(first, last);
            }
            close = wm::button("color-proof-back", &tr!("color-pins-edit-marks"))
                .show(ui, theme)
                .clicked();
            if action(
                ui,
                "color-proof-out",
                &tr!("color-pins-zoom-out"),
                Icon::ZoomOut,
                self.zoom > 1.,
            ) {
                self.magnify(1. / 1.5, Vec2::ZERO);
            }
            if action(
                ui,
                "color-proof-in",
                &tr!("color-pins-zoom-in"),
                Icon::ZoomIn,
                self.zoom < 8.,
            ) {
                self.magnify(1.5, Vec2::ZERO);
            }
            if wm::button("color-proof-fit", &tr!("color-pins-fit"))
                .show(ui, theme)
                .clicked()
            {
                self.zoom = 1.;
                self.pan = Vec2::ZERO;
            }
        });
        if frame != self.frame {
            self.playing = None;
            self.frame = frame;
        }
        if let Some(delay) = self.advance(now, first, last, fps) {
            ui.ctx().request_repaint_after(delay);
        }
        close
    }

    fn magnify(&mut self, factor: f32, offset: Vec2) {
        let old = self.zoom;
        self.zoom = (self.zoom * factor).clamp(1., 8.);
        self.pan = offset + (self.pan - offset) * (self.zoom / old);
    }

    fn draw(&mut self, ui: &mut Ui, theme: &Theme, height: f32) {
        let Some(handle) = self.image.as_ref() else {
            note(ui, &tr!("color-pins-proof-unsupported"), theme);
            return;
        };
        let (id, size) = (handle.id(), handle.size_vec2());
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width().max(theme.space(Space::P48)), height),
            Sense::drag(),
        );
        if response.hovered() {
            let (wheel, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let ratio = if pinch != 1. {
                pinch
            } else {
                (wheel * 0.006).exp()
            };
            if (ratio - 1.).abs() > 0.001 {
                self.magnify(
                    ratio,
                    response.hover_pos().unwrap_or(rect.center()) - rect.center(),
                );
            }
        }
        if response.dragged() {
            self.pan += response.drag_delta();
        }
        let fit = (rect.width() / size.x).min(rect.height() / size.y);
        let full = size * (fit * self.zoom);
        let limit = (full - rect.size()).max(Vec2::ZERO) * 0.5;
        self.pan = self.pan.clamp(-limit, limit);
        let area = Rect::from_center_size(rect.center() + self.pan, full);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, theme.control_radius, theme.void);
        painter.image(
            id,
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            crate::panels::run_button::UNTINTED,
        );
    }
}

impl Review {
    fn drawing_on(&self, arena: &Arena, frame: u32) -> Option<usize> {
        let sequence = anim::timeline(arena, self.page)?;
        let index = anim::track_of(sequence, self.folder)?;
        let cel = anim::cel_at(&sequence.tracks[index], sequence.rate, frame)?;
        let ink = pins::ink_for_cel(arena, cel)?;
        self.run.drawings().iter().position(|d| d.ink == ink)
    }

    pub(super) fn enter_proof(&mut self, arena: &Arena) {
        let opening = self.opening.clamp(self.first, self.last);
        let frame = if self.drawing_on(arena, opening) == Some(self.current) {
            opening
        } else {
            self.run.drawings()[self.current].frame
        };
        self.view.invalidate();
        self.proof = Some(Proof::at(frame));
    }

    pub(super) fn proof(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let Some(mut proof) = self.proof.take() else {
            return;
        };
        let fps = anim::timeline(arena, self.page).map_or(12., anim::fps);
        let close = proof.transport(ui, theme, self.first, self.last, fps);
        let index = self.drawing_on(arena, proof.frame);
        if let Some(i) = index
            && self.current != i
        {
            self.current = i;
            self.view.invalidate();
        }
        if close {
            self.opening = proof.frame;
            ui.ctx().request_repaint();
            return;
        }
        // Only navigation is accessible while in this mode. A stale
        // arena has already been rejected by Review::show. Remember a
        // declined drawing too, so idle repaints never retry the render.
        let side = ui
            .input(|i| i.max_texture_side)
            .min(if proof.playing.is_some() { 512 } else { 1024 }) as u32;
        if proof.displayed != Some((proof.frame, side)) {
            proof.displayed = Some((proof.frame, side));
            proof.image = None;
            let pixels = if let Some(i) = index {
                sue_picture::composite::preview_auto_paint_at(
                    arena,
                    self.page,
                    &self.run.drawings()[i],
                    self.run.pins(),
                    proof.frame,
                    [side; 2],
                )
            } else {
                anim::frame_view(arena, self.page, proof.frame, None, Some(false)).and_then(
                    |view| {
                        sue_picture::composite::preview_frame(
                            arena, self.page, [side; 2], &view, None,
                        )
                    },
                )
            };
            if let Some((rgba, shape)) = pixels {
                let image = ColorImage::from_rgba_unmultiplied(shape.map(|n| n as usize), &rgba);
                proof.image = Some(ui.ctx().load_texture(
                    "animation-all-layers",
                    image,
                    TextureOptions::LINEAR,
                ));
            }
        }
        let status = if let Some(i) = index {
            tr!(
                "color-pins-current",
                frame = proof.frame + 1,
                name = self.run.drawings()[i].name.as_str()
            )
        } else {
            tr!("color-pins-proof-empty")
        };
        let hint = tr!("color-pins-proof-view");
        let caption_height = |line: &str| {
            ui.painter()
                .layout(
                    line.into(),
                    theme.text_font(TextRole::Caption),
                    theme.text_muted(),
                    ui.available_width(),
                )
                .size()
                .y
        };
        let reserve =
            caption_height(&status) + caption_height(&hint) + 3. * ui.spacing().item_spacing.y;
        let height = (ui.available_height() - reserve)
            .min(ui.ctx().content_rect().height() * 0.70)
            .clamp(136., 560.);
        proof.draw(ui, theme, height);
        if proof.image.is_some() {
            note(ui, &status, theme);
            note(ui, &hint, theme);
        } else {
            proof.playing = None;
        }
        self.proof = Some(proof);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use sue_core::ReversibleTransaction;
    use sue_wm::ui::Density;

    #[test]
    fn playback_uses_the_selected_range_and_elapsed_time() {
        let mut proof = Proof::at(12);
        proof.playing = Some((1., 12));
        for (time, want) in [(1., 12), (1.125, 13), (1.25, 10), (1.75, 10), (3.375, 11)] {
            let delay = proof.advance(time, 10, 13, 8.).unwrap();
            assert_eq!(proof.frame, want);
            assert_eq!(delay, std::time::Duration::from_millis(125));
        }
        proof.playing = None;
        assert!(proof.advance(4., 10, 13, 8.).is_none());
        assert_eq!(proof.frame, 11);
    }

    #[test]
    fn playback_tracks_reuse_and_blanks_without_writing_to_mark_or_document() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut rice = sue_rice::RiceSchema::new();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = Theme::from_rice(&rice);
        for (width, density) in [(316., Density::Touch), (770., Density::Regular)] {
            let (mut arena, mut review) = super::super::tests::scene(7);
            let revision = arena.revision();
            review.place(None, [42., 28.]);
            while !review.run.step(&arena).unwrap() {}
            let before = review.run.pins().clone();
            review.enter_proof(&arena);
            assert_eq!(review.proof.as_ref().unwrap().frame, 7);
            let ctx = egui::Context::default();
            theme.apply(&ctx, None, None);
            let mut tick = 0;
            let mut show = |review: &mut Review, arena: &Arena, events| {
                tick += 1;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 680.))),
                    time: Some(tick as f64 / 60.),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    density.scope(ui, |ui| {
                        review.show(ui, &theme, arena);
                    });
                });
                out.textures_delta.clear();
            };
            for (frame, index) in [
                (7, Some(0)),
                (6, Some(0)),
                (4, None),
                (3, Some(1)),
                (2, Some(1)),
                (1, Some(0)),
            ] {
                assert_eq!(review.drawing_on(&arena, frame), index);
                review.proof.as_mut().unwrap().frame = frame;
                show(&mut review, &arena, vec![]);
                let proof = review.proof.as_ref().unwrap();
                let id = proof.image.as_ref().unwrap().id();
                assert_eq!(proof.displayed.unwrap().0, frame);
                if let Some(i) = index {
                    assert_eq!(review.current, i);
                }
                show(&mut review, &arena, vec![]);
                assert_eq!(
                    review.proof.as_ref().unwrap().image.as_ref().unwrap().id(),
                    id
                );
            }
            let p = pos2(width * 0.5, 350.);
            for pressed in [true, false] {
                show(
                    &mut review,
                    &arena,
                    vec![
                        Event::PointerMoved(p),
                        Event::PointerButton {
                            pos: p,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
            assert_eq!(&before, review.run.pins());
            assert_eq!(arena.revision(), revision);
            assert_eq!(review.history.len(), 1);
            assert!(review.can_apply());
            let mut edit = review.run.edit(&arena, true).unwrap();
            edit.apply(&mut arena).unwrap();
            show(&mut review, &arena, vec![]);
            assert!(review.error.is_some());
            assert!(!review.can_apply());
        }
    }
}
