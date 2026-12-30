//! Puppet warp on the canvas: its pins, the mesh they bend, and its bar.
//!
//! A click puts a pin (or, with Click to add pins off, starts a box that
//! picks the pins in it); a click on a pin picks it, Shift and click picks
//! several, and a drag moves the picked pins together. Picked pins show a
//! ring: dragging the ring turns them (Shift in steps of 15 degrees), and
//! the part of the drawing under each turns with it. Alt and click takes a
//! pin away, Delete takes the picked ones away.
//!
//! The bar over the canvas holds what Clip Studio Paint keeps in Puppet
//! warp's Tool Property (Keep original image, Expansion, Show mesh, Click
//! pin, Select pins, Correct pin rotation, the interpolation) with Reset,
//! Cancel and OK. Each part of the drawing bends only by the pins on it
//! (`sue_picture::warp::puppet`).

use egui::{Id, Key, Rect, Ui, Vec2, pos2};
use sue_core::{Depth, RasterTile2D};
use sue_wm::icons::Icon;
use sue_wm::ui::{Elevation, Radius, Space, TextRole, Tip};
use sue_wm::{AppletContext, Theme};

use crate::doc;
use crate::studio::{Gesture, SuePaint, WarpSession};
use crate::warp::{Interpolation, Pin, PuppetSettings};

/// How far from a picked pin, in points, its ring lies.
pub(crate) const RING: f32 = 22.0;

/// What a drag on puppet warp's pins does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PinHow {
    /// Moves the picked pins.
    Move,
    /// Turns the picked pins around `about` (layer pixels).
    Turn { about: [f32; 2] },
    /// Picks the pins in a box (adding to those picked when `add`).
    Pick { add: bool },
}

/// A drag on puppet warp's pins: where it began and where it is now
/// (layer pixels), the pins as they were, and what it does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PinDrag {
    pub start: [f32; 2],
    pub now: [f32; 2],
    pub before: Vec<Pin>,
    pub how: PinHow,
}

/// The middle of the picked pins.
#[must_use]
pub(crate) fn picked_middle(pins: &[Pin]) -> Option<[f32; 2]> {
    let picked: Vec<&Pin> = pins.iter().filter(|pin| pin.picked).collect();
    if picked.is_empty() {
        return None;
    }
    let count = picked.len() as f32;
    let sum = picked.iter().fold([0.0, 0.0], |sum, pin| {
        [sum[0] + pin.to[0], sum[1] + pin.to[1]]
    });
    Some([sum[0] / count, sum[1] / count])
}

impl PinDrag {
    /// The pins with this drag carried to `now` (layer pixels), turning
    /// in steps of `step` radians when above nothing.
    #[must_use]
    pub(crate) fn applied(&self, now: [f32; 2], step: f32) -> Vec<Pin> {
        let mut pins = self.before.clone();
        match self.how {
            PinHow::Move => crate::warp::move_picked(
                &mut pins,
                [now[0] - self.start[0], now[1] - self.start[1]],
            ),
            PinHow::Turn { about } => {
                let angle = crate::transform::drag_angle(about, self.start, now, step);
                crate::warp::turn_picked(&mut pins, about, angle);
            }
            PinHow::Pick { add } => crate::warp::pick_inside(
                &mut pins,
                [self.start[0], self.start[1], now[0], now[1]],
                add,
            ),
        }
        pins
    }
}

impl WarpSession {
    pub(crate) fn source(&self) -> &RasterTile2D {
        self.selected.as_ref().unwrap_or(&self.before)
    }

    /// With a selection, stationary faces stay in the base. Drawing the
    /// lifted half of an opaque pixel over its other half would give it
    /// only three quarters of its original opacity.
    pub(crate) fn fixed_faces(&self, keep: bool) -> usize {
        if !keep && self.selected.is_some() {
            self.mesh.partition_point(|(from, to)| from == to)
        } else {
            0
        }
    }

    /// Put back the pixels outside the selection, including the fraction
    /// of each feathered pixel that was not lifted.
    pub(crate) fn fill_base<S: Depth>(&self, pixels: &mut [S], keep: bool) {
        let before = S::read(&self.before).unwrap_or_default();
        if keep {
            pixels.copy_from_slice(&before);
        } else if let Some(piece) = self.selected.as_ref().and_then(S::read) {
            pixels.copy_from_slice(&before);
            for (p, s) in pixels
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(piece.as_chunks::<4>().0)
            {
                p[3] = S::of_raw(p[3].raw() - s[3].raw());
                if p[3] == S::ZERO && s[3] != S::ZERO {
                    p[..3].fill(S::ZERO);
                }
            }
            crate::warp::draw_bend(
                (pixels, self.size),
                (&before, self.size),
                &self.mesh[..self.fixed_faces(false)],
                Interpolation::Nearest,
                false,
            );
        } else {
            pixels.fill(S::ZERO);
        }
    }

    pub(crate) fn changed(&self) -> bool {
        self.pins
            .iter()
            .any(|pin| pin.from != pin.to || pin.angle != 0.)
    }

    /// Limit the density of the interactive mesh for a large photo. A
    /// smaller image keeps its fine mesh. Even a 6000 x 4000 photo fits
    /// in 32K squares and only the final render touches each output pixel.
    fn step(size: [u32; 2], requested: u32) -> u32 {
        let [w, h] = size;
        let mut step = requested.max(2);
        while u64::from(w.div_ceil(step)) * u64::from(h.div_ceil(step)) > 32768 {
            step = step.saturating_add((step / 4).max(1));
        }
        step
    }

    /// A pin drag moves mesh vertices, not the original silhouette.
    pub(crate) fn project(&mut self, settings: &PuppetSettings) {
        if self.shown_settings == Some(*settings) && self.pins == self.shown {
            return;
        }
        if self.silhouette.is_none()
            || self.shown_settings.is_none_or(|last| {
                last.spacing != settings.spacing || last.expansion != settings.expansion
            })
        {
            self.binding = None;
            self.silhouette = Some(crate::warp::PuppetMesh::build(
                self.source().bytes().unwrap_or_default(),
                self.size[0],
                self.size[1],
                Self::step(self.size, settings.spacing),
                settings.expansion,
            ));
        }
        if let Some(mesh) = &self.silhouette {
            if self.binding.is_none()
                || !self
                    .pins
                    .iter()
                    .map(|p| p.from)
                    .eq(self.shown.iter().map(|p| p.from))
            {
                self.binding = Some(mesh.bind(&self.pins));
            }
            if let Some(binding) = &self.binding {
                let mut faces = binding.bent(&self.pins, settings);
                if self.selected.is_some() && !settings.keep_original {
                    // Preserve the draw order within each group. Reuse
                    // the drag's base until a different region moves.
                    faces.sort_by_key(|(from, to)| from != to);
                    if self.bare == Some(false)
                        && self.mesh[..self.fixed_faces(false)]
                            != faces[..faces.partition_point(|(from, to)| from == to)]
                    {
                        self.bare = None;
                    }
                }
                self.mesh = faces;
            }
        }
        self.shown.clone_from(&self.pins);
        self.shown_settings = Some(*settings);
    }

    fn outside(&self) -> bool {
        let [w, h] = self.size.map(|v| v as f32);
        self.mesh.iter().any(|(_, to)| {
            to.iter()
                .any(|[x, y]| *x < 0. || *y < 0. || *x > w || *y > h)
        })
    }

    pub(crate) fn bend<S: Depth>(&self, settings: &PuppetSettings) -> Vec<S> {
        let source = S::read(self.source()).unwrap_or_default();
        let mut pixels = vec![S::ZERO; source.len()];
        self.fill_base(&mut pixels, settings.keep_original);
        crate::warp::draw_bend(
            (&mut pixels, self.size),
            (&source, self.size),
            &self.mesh[self.fixed_faces(settings.keep_original)..],
            settings.interpolation,
            true,
        );
        pixels
    }

    /// The layer bent, at its own depth.
    pub(crate) fn bent(&self, settings: &PuppetSettings) -> Option<RasterTile2D> {
        let [width, height] = self.size;
        let format = self.before.format();
        if self.before.is_deep() {
            u16::raster(width, height, format, self.bend(settings)).ok()
        } else {
            u8::raster(width, height, format, self.bend(settings)).ok()
        }
    }
}

impl SuePaint {
    /// Paint an inexpensive textured mesh while moving the pins. For an
    /// off-edge bend this remains until Apply can grow the original layer.
    pub(crate) fn puppet_preview(&mut self, cx: &mut AppletContext<'_>) {
        let settings = self.transform_prefs.puppet;
        let Some(warp) = self.warp.as_mut() else {
            return;
        };
        let unchanged = warp.pins == warp.shown && warp.shown_settings == Some(settings);
        if unchanged && warp.bare.is_none() {
            return;
        }
        warp.project(&settings);
        let moved = warp.changed();
        let floating =
            moved && (matches!(self.gesture, Some(Gesture::Pin { .. })) || warp.outside());
        let base = floating.then_some(settings.keep_original);
        if base.is_some() && base == warp.bare {
            return;
        }
        // On screen the bend shows in 8 bits; Apply bends every bit.
        let pixels = (!floating && moved).then(|| warp.bend::<u8>(&settings));
        let before = warp.before.bytes().unwrap_or_default();
        if let Some(bytes) = doc::raster_mut(&mut cx.world.arena, warp.layer)
            .and_then(RasterTile2D::bytes_mut)
            .filter(|bytes| bytes.len() == before.len())
        {
            if base == Some(false) {
                warp.fill_base(bytes, false);
            } else {
                bytes.copy_from_slice(pixels.as_deref().unwrap_or(before));
            }
        }
        warp.bare = base;
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }

    /// Puppet warp's pins, the mesh they bend, a box picking pins, and its
    /// bar (the settings, Reset, Cancel, OK; Enter keeps the bend, Esc
    /// puts the layer back, Delete takes the picked pins away).
    pub(super) fn warp_ui(
        &mut self,
        ui: &mut Ui,
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(warp) = self.warp.as_mut() else {
            return;
        };
        let Some(view) = self.docs.get(self.active).map(|doc| doc.view) else {
            return;
        };
        let offset = [warp.offset[0] as f32, warp.offset[1] as f32];
        let screen =
            |p: [f32; 2]| view.to_screen(viewport, size, pos2(p[0] + offset[0], p[1] + offset[1]));
        let painter = ui.painter().with_clip_rect(viewport);
        if let Some(keep) = warp.bare {
            let fixed = warp.fixed_faces(keep);
            let surface = crate::transform_ui::Ghost::pinned(
                &mut warp.ghost,
                ui.ctx(),
                (
                    warp.selected
                        .as_ref()
                        .unwrap_or(&warp.before)
                        .bytes()
                        .unwrap_or_default(),
                    warp.size,
                ),
                self.transform_prefs.puppet.interpolation == Interpolation::Nearest,
                &screen,
                &warp.mesh[fixed..],
            );
            painter.add(egui::Shape::mesh(surface));
        }
        // Show exactly the faces used for the textured preview. Fade
        // dense lines at low zoom without dropping the diagonal edges.
        if self.transform_prefs.puppet.show_mesh {
            let step = warp.silhouette.as_ref().map_or(8., |s| s.spacing as f32);
            let gap = screen([0., 0.]).distance(screen([step, 0.]));
            let opacity = (gap / 22.).clamp(0.16, 0.72);
            for &(_, face) in &warp.mesh {
                let points = face.map(screen);
                if Rect::from_points(&points).intersects(viewport) {
                    super::marks::mesh(&painter, points.to_vec(), theme, opacity);
                }
            }
        }
        let drag = match &self.gesture {
            Some(Gesture::Pin { drag, .. }) => Some(drag.clone()),
            _ => None,
        };
        for (index, pin) in warp.pins.iter().enumerate() {
            let at = screen(pin.to);
            crate::launchers::note_mark(ui.ctx(), &format!("pin.{index}"), at);
            super::marks::pin(&painter, at, pin.angle, pin.picked, theme);
            if pin.picked {
                super::marks::ring(&painter, at, RING, theme);
            }
        }
        if let Some(PinDrag {
            start,
            now,
            how: PinHow::Pick { .. },
            ..
        }) = &drag
        {
            let corners = [
                [start[0], start[1]],
                [now[0], start[1]],
                [now[0], now[1]],
                [start[0], now[1]],
            ]
            .map(screen);
            for edge in 0..4 {
                super::marks::dashed(&painter, corners[edge], corners[(edge + 1) % 4], theme);
            }
        }
        let modal = self.touch_popup() || self.sheet.is_some();
        let action = self.puppet_bar(ui, viewport, theme);
        let (enter, escape, delete) = ui.input(|input| {
            (
                input.key_pressed(Key::Enter),
                input.key_pressed(Key::Escape),
                input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace),
            )
        });
        let typing = modal || ui.ctx().text_edit_focused();
        let action = if enter && !typing {
            Some(BarAction::Ok)
        } else if escape && !typing {
            Some(BarAction::Cancel)
        } else if delete && !typing {
            Some(BarAction::DeletePicked)
        } else {
            action
        };
        match action {
            Some(BarAction::Reset) => {
                if let Some(warp) = self.warp.as_mut() {
                    warp.pins.clear();
                }
                self.warp_preview(cx);
            }
            Some(BarAction::DeletePicked) => {
                if let Some(warp) = self.warp.as_mut() {
                    warp.pins.retain(|pin| !pin.picked);
                }
                self.warp_preview(cx);
            }
            Some(BarAction::Cancel) => self.finish_warp(cx, false),
            Some(BarAction::Ok) => self.finish_warp(cx, true),
            None => self.warp_preview(cx),
        }
    }

    /// Puppet warp's bar over the canvas.
    #[expect(clippy::too_many_lines, reason = "one control after another")]
    fn puppet_bar(&mut self, ui: &mut Ui, viewport: Rect, theme: &Theme) -> Option<BarAction> {
        use crate::transform_ui::compact;
        let pins = self.warp.as_ref().map_or(0, |warp| warp.pins.len());
        let picked = self
            .warp
            .as_ref()
            .is_some_and(|w| w.pins.iter().any(|p| p.picked));
        let settings = &mut self.transform_prefs.puppet;
        let mut action = None;
        let gap = theme.space(Space::P4);
        let frame = egui::Frame::new()
            .fill(theme.surface(2))
            .stroke(theme.hairline())
            .corner_radius(theme.corner(Radius::Lg))
            .shadow(theme.elevation(Elevation::Raised))
            .inner_margin(egui::Margin::same(gap.round() as i8));
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let small = touch || compact::needed(ui, viewport);
        let band =
            if touch {
                let band = self
                    .touch
                    .actions
                    .as_mut()
                    .filter(|b| b.is(crate::launchers::touch::Kind::Pins))?;
                action = compact::docked(ui, theme, band, compact::Editing::Pins(pins, picked))
                    .map(|op| match op {
                        compact::Action::Reset => BarAction::Reset,
                        compact::Action::Apply => BarAction::Ok,
                        compact::Action::Cancel => BarAction::Cancel,
                        compact::Action::Delete => BarAction::DeletePicked,
                    });
                if !band.details {
                    return action;
                }
                Some(band)
            } else {
                None
            };
        let sheet_action = compact::host(
            ui,
            viewport,
            theme,
            Id::unique("sue-paint-warp-bar"),
            frame,
            band,
            |ui| {
                if !touch {
                    ui.set_max_width((viewport.width() - theme.space(Space::P32)).max(90.));
                }
                if small && !touch {
                    let (pressed, expanded) =
                        compact::row(ui, viewport, theme, compact::Editing::Pins(pins, picked));
                    action = pressed.map(|op| match op {
                        compact::Action::Reset => BarAction::Reset,
                        compact::Action::Apply => BarAction::Ok,
                        compact::Action::Cancel => BarAction::Cancel,
                        compact::Action::Delete => BarAction::DeletePicked,
                    });
                    if !expanded {
                        return;
                    }
                }
                let mut fields = |ui: &mut Ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(gap);
                        ui.label(
                            egui::RichText::new(tr!("puppet-warp-2"))
                                .font(theme.text_font(TextRole::Body))
                                .color(theme.text),
                        );
                        if small {
                            ui.add_space(gap);
                        }
                        let count = match pins {
                            0 => tr!("click-to-put-pins"),
                            1 => tr!("n-1-pin"),
                            count => tr!("pins", count = count),
                        };
                        let help = tr!("puppet-pins-help");
                        let said = ui.add(
                            egui::Label::new(
                                egui::RichText::new(count)
                                    .font(theme.text_font(TextRole::Caption))
                                    .color(theme.text_muted()),
                            )
                            .extend(),
                        );
                        sue_wm::ui::tooltip(said, &Tip::new(&help), theme);
                        if small {
                            ui.end_row();
                        }
                        let switches: [(&str, String, String, &mut bool); 5] = [
                            (
                                "original",
                                tr!("keep-original-image"),
                                tr!("puppet-keep-original-help"),
                                &mut settings.keep_original,
                            ),
                            (
                                "mesh",
                                tr!("puppet-show-mesh"),
                                String::new(),
                                &mut settings.show_mesh,
                            ),
                            (
                                "click",
                                tr!("puppet-click-pin"),
                                tr!("puppet-click-pin-help"),
                                &mut settings.click_adds_pins,
                            ),
                            (
                                "select",
                                tr!("puppet-select-pins"),
                                tr!("puppet-select-pins-help"),
                                &mut settings.select_pins,
                            ),
                            (
                                "rotation",
                                tr!("puppet-correct-rotation"),
                                tr!("puppet-correct-rotation-help"),
                                &mut settings.correct_pin_rotation,
                            ),
                        ];
                        for (salt, name, help, on) in switches {
                            compact::reserve(ui, theme, &name, 56.);
                            let flip = sue_wm::ui::switch(("sue-paint-puppet", salt), &name, *on)
                                .show(ui, theme);
                            if flip.clicked() {
                                *on = !*on;
                            }
                            sue_wm::ui::tooltip(flip, &Tip::new(&name).help(&help), theme);
                        }
                        let expansion = tr!("puppet-expansion");
                        let mut reach = f64::from(settings.expansion);
                        let pixels = tr!("puppet-pixels");
                        if small {
                            ui.end_row();
                        }
                        compact::reserve(ui, theme, &expansion, 88.);
                        crate::transform_ui::caption(ui, &expansion, theme);
                        let field =
                            sue_wm::ui::number_field("sue-paint-puppet-expansion", &mut reach)
                                .width(theme.space(Space::P48) + theme.space(Space::P24))
                                .range(0.0..=64.0)
                                .suffix(&pixels)
                                .label(&expansion)
                                .show(ui, theme);
                        if field.changed() {
                            settings.expansion = reach as f32;
                        }
                        sue_wm::ui::tooltip(
                            field,
                            &Tip::new(&expansion).help(&tr!("puppet-expansion-help")),
                            theme,
                        );
                        let interpolation = tr!("puppet-interpolation");
                        let ways = [tr!("interpolation-smooth"), tr!("interpolation-hard")];
                        let mut way = usize::from(settings.interpolation == Interpolation::Nearest);
                        compact::reserve(ui, theme, &interpolation, 144.);
                        crate::transform_ui::caption(ui, &interpolation, theme);
                        let picked =
                            sue_wm::ui::dropdown("sue-paint-puppet-interpolation", &mut way, &ways)
                                .label(&interpolation)
                                .show(ui, theme);
                        if picked.changed() {
                            settings.interpolation = if way == 1 {
                                Interpolation::Nearest
                            } else {
                                Interpolation::Smooth
                            };
                        }
                        sue_wm::ui::tooltip(picked, &Tip::new(&interpolation), theme);
                        if small {
                            return;
                        }
                        let reset = tr!("reset");
                        let pressed = sue_wm::ui::button("sue-paint-puppet-reset", &reset)
                            .icon(Icon::Reset)
                            .show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Reset);
                        }
                        sue_wm::ui::tooltip(
                            pressed,
                            &Tip::new(&reset).help(&tr!("take-every-pin-away")),
                            theme,
                        );
                        let cancel = tr!("cancel");
                        let pressed =
                            sue_wm::ui::button("sue-paint-puppet-cancel", &cancel).show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Cancel);
                        }
                        sue_wm::ui::tooltip(pressed, &Tip::new(&cancel).shortcut("Esc"), theme);
                        let ok = tr!("ok");
                        let pressed = sue_wm::ui::button("sue-paint-puppet-ok", &ok)
                            .primary()
                            .show(ui, theme);
                        if pressed.clicked() {
                            action = Some(BarAction::Ok);
                        }
                        sue_wm::ui::tooltip(pressed, &Tip::new(&ok).shortcut("Enter"), theme);
                    });
                };
                if small && !touch {
                    compact::details(ui, viewport, theme, fields);
                } else {
                    fields(ui);
                }
            },
        );
        match sheet_action {
            Some(compact::Action::Apply) => Some(BarAction::Ok),
            Some(compact::Action::Cancel) => Some(BarAction::Cancel),
            _ => action,
        }
    }
}

/// What puppet warp's bar or keys asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarAction {
    Reset,
    DeletePicked,
    Cancel,
    Ok,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puppet_selection_masks_the_mesh_preview_commit_and_history() {
        use crate::canvas::fill::tests::{SIZE, picture, with_layers};
        use crate::select::{Op, Selection};
        let ink = picture(|x, y| (5..55).contains(&x) && (12..24).contains(&y));
        with_layers(vec![(ink.clone(), false)], |paint, cx, layers| {
            let mut mask = Selection::new(SIZE[0], SIZE[1]);
            mask.rect([15, 12, 30, 24], Op::Replace);
            paint.doc_mut().unwrap().selection = Some(mask);
            paint.transform_prefs.puppet.expansion = 0.;
            let pixels = |cx: &AppletContext<'_>| {
                doc::raster(&cx.world.arena, layers[0])
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .to_vec()
            };
            let depth = cx.history.depth();
            paint.start_warp(cx);
            paint.warp_preview(cx);
            let warp = paint.warp.as_mut().unwrap();
            assert!(crate::warp::pin_on_mesh([8., 18.], &warp.mesh).is_none());
            let pin = crate::warp::pin_on_mesh([20., 18.], &warp.mesh).unwrap();
            warp.pins.push(pin.dragged([20., 6.]));
            paint.warp_preview(cx);
            let preview = pixels(cx);
            assert_eq!(
                preview,
                picture(|x, y| {
                    if (15..30).contains(&x) {
                        y < 12
                    } else {
                        (5..55).contains(&x) && (12..24).contains(&y)
                    }
                })
            );
            assert_eq!(cx.history.depth(), depth);
            paint.finish_warp(cx, true);
            assert_eq!(pixels(cx), preview);
            assert_eq!(cx.history.depth(), depth + 1);
            assert!(cx.undo(false).unwrap());
            assert_eq!(pixels(cx), ink);
            assert!(cx.undo(true).unwrap());
            assert_eq!(pixels(cx), preview);
            assert!(cx.undo(false).unwrap());

            // The same mask and stationary pixels survive a bend that
            // grows the original raster at the left edge.
            paint.start_warp(cx);
            paint
                .warp
                .as_mut()
                .unwrap()
                .pins
                .push(pin.dragged([0., 18.]));
            paint.finish_warp(cx, true);
            let grown = doc::raster(&cx.world.arena, layers[0]).unwrap();
            assert_eq!(grown.width(), 85);
            for x in 0..85 {
                let alpha = grown.bytes().unwrap()[(16 * 85 + x) * 4 + 3];
                assert_eq!(alpha > 0, x < 20 || (35..60).contains(&x));
            }
            assert!(cx.undo(false).unwrap());
            assert_eq!(pixels(cx), ink);
        });
    }

    #[test]
    fn feathered_puppet_preserves_stationary_ink_and_splits_moving_ink() {
        use crate::canvas::fill::tests::{SIZE, with_layers};
        use crate::select::Selection;
        let [w, h] = SIZE;
        let mut ink = vec![0; (w * h * 4) as usize];
        let mut mask = vec![0; (w * h) as usize];
        for y in 8..24 {
            for x in (12..20).chain(44..52) {
                let i = (y * w + x) as usize;
                let alpha = if y < 16 { 255 } else { 143 };
                ink[i * 4..][..4].copy_from_slice(&[80, 35, 187, alpha]);
                mask[i] = 128;
            }
        }
        with_layers(vec![(ink.clone(), false)], |paint, cx, layers| {
            paint.doc_mut().unwrap().selection = Selection::from_mask(w, h, mask);
            paint.transform_prefs.puppet.expansion = 0.;
            // An in-bounds bend and one that grows the raster on the left.
            for (target, pad) in [(32, 0), (0, 4)] {
                paint.start_warp(cx);
                let pin = Pin::at([16., 16.]).dragged([target as f32, 16.]);
                paint.warp.as_mut().unwrap().pins.push(pin);
                paint.warp_preview(cx);
                let check = |cx: &AppletContext<'_>, shift: u32, floating: bool| {
                    let raster = doc::raster(&cx.world.arena, layers[0]).unwrap();
                    assert_eq!(raster.width(), w + shift);
                    let bytes = raster.bytes().unwrap();
                    for (y, original, left, lifted) in [(10, 255, 127, 128), (20, 143, 71, 72)] {
                        let pixel = |x: u32| {
                            let i = ((y * raster.width() + x + shift) * 4) as usize;
                            &bytes[i..i + 4]
                        };
                        assert_eq!(pixel(48), [80, 35, 187, original]);
                        assert_eq!(pixel(16), [80, 35, 187, left]);
                        if !floating {
                            assert_eq!(pixel(target), [80, 35, 187, lifted]);
                        }
                    }
                };
                // Outside the layer the lifted part is a textured overlay.
                check(cx, 0, pad > 0);
                paint.finish_warp(cx, true);
                check(cx, pad, false);
                assert!(cx.undo(false).unwrap());
                let restored = doc::raster(&cx.world.arena, layers[0]).unwrap();
                assert_eq!(restored.bytes().unwrap(), ink.as_slice());
            }
        });
    }

    #[test]
    fn large_photo_pin_mesh_has_a_bounded_interactive_cost() {
        for size in [[6000, 4000], [48000, 72], [16384, 16384]] {
            let step = WarpSession::step(size, 8);
            assert!(size[0].div_ceil(step) * size[1].div_ceil(step) <= 32768);
        }
        assert_eq!(WarpSession::step([620, 380], 8), 8);
    }

    #[test]
    fn a_pin_drag_moves_turns_or_picks() {
        let mut a = Pin::at([0.0, 0.0]);
        a.picked = true;
        let b = Pin::at([10.0, 0.0]);
        let drag = |how| PinDrag {
            start: [0.0, 0.0],
            now: [0.0, 0.0],
            before: vec![a, b],
            how,
        };
        // Moving carries only the picked pin.
        let moved = drag(PinHow::Move).applied([3.0, 4.0], 0.0);
        assert_eq!(moved[0].to, [3.0, 4.0]);
        assert_eq!(moved[1].to, [10.0, 0.0]);
        // Turning about the pin turns the part under it, not where it is.
        let mut turn = drag(PinHow::Turn { about: [0.0, 0.0] });
        turn.start = [10.0, 0.0];
        let turned = turn.applied([0.0, 10.0], 0.0);
        assert!((turned[0].angle - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
        assert_eq!(turned[0].to, [0.0, 0.0]);
        assert_eq!(turned[1].angle, 0.0, "the other pin is not picked");
        // A box picks what is in it.
        let picked = drag(PinHow::Pick { add: false }).applied([12.0, 2.0], 0.0);
        assert!(picked[0].picked && picked[1].picked);
        let mut away = drag(PinHow::Pick { add: false });
        away.start = [5.0, -1.0];
        let only = away.applied([12.0, 2.0], 0.0);
        assert!(!only[0].picked && only[1].picked);
        assert_eq!(picked_middle(&only), Some([10.0, 0.0]));
        assert_eq!(picked_middle(&[b]), None);
    }
}
