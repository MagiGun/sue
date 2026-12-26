//! A setting shared by painting, filling and selecting. Each button
//! shows the same enlarged stroke at a different edge width.

use egui::{Color32, Mesh, Painter, Rect, Sense, Ui, pos2, vec2};
use sue_brush::raster::RoundTip;
use sue_wm::ui::{self, Density, TextRole};

use super::{Category, Rows};
use crate::brush::AntiAlias;

impl Rows<'_> {
    pub(super) fn anti_aliasing(&mut self, ui: &mut Ui, id: &str, value: &mut AntiAlias) {
        let name = tr!("anti-aliasing");
        self.named_row(
            ui,
            id,
            Category::AntiAliasing,
            &name,
            |ui, theme, enabled| {
                let levels = AntiAlias::ALL;
                let labels = levels.map(AntiAlias::label);
                let chosen = levels.iter().position(|level| *level == *value);
                let strip = ui::segmented(("sue-paint-tool-choice", id), &labels, chosen)
                    .samples(&name, sample)
                    .enabled(enabled)
                    .full_width();
                // No dynamics button on this row. Use the full space to
                // the right, or put the label above all four cells.
                let grid = ui::property_grid();
                let density = Density::of(ui);
                let room = grid.cells(ui.available_rect_before_wrap(), density);
                let font = theme.text_font(TextRole::Body);
                let label = ui.painter().layout_no_wrap(name.clone(), font, theme.text);
                let field = if room.field().width() >= strip.size(ui.painter(), theme, density).x
                    && room.label.width() >= label.size().x
                {
                    grid.row(ui, theme, &name).field()
                } else {
                    let size = vec2(ui.available_width().max(0.0), label.size().y);
                    let (title, _) = ui.allocate_exact_size(size, Sense::hover());
                    ui::property_label(ui, theme, title, &name);
                    grid.label_width(0.0).row(ui, theme, "").field()
                };
                if let Some(index) = strip.show_at(ui, field, theme).picked {
                    *value = levels[index];
                }
            },
        );
    }
}

const SIDE: usize = 8;

/// Two parallel edges of a diagonal mark at the brush engine's four
/// actual filter widths. The normal (0.6, 0.8) has unit length.
fn coverage(tip: &RoundTip, x: usize, y: usize) -> f32 {
    let center = (SIDE - 1) as f32 * 0.5;
    let distance = 0.6 * (x as f32 - center) + 0.8 * (y as f32 - center);
    let radius = 1.25;
    tip.hard_at(distance.abs() - radius, radius)
}

fn sample(painter: &Painter, square: Rect, index: usize, ink: Color32) {
    let tip = RoundTip::hard(AntiAlias::ALL[index].edge());
    let scale = painter.pixels_per_point();
    let snap = |v: f32| (v * scale).round() / scale;
    let step = square.width() / SIDE as f32;
    let point = |x: usize, y: usize| {
        pos2(
            snap(square.left() + step * x as f32),
            snap(square.top() + step * y as f32),
        )
    };
    // A single mesh keeps the enlarged pixels sharp. Individual filled
    // rectangles would soften the seams between adjacent samples.
    let mut mesh = Mesh::default();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let alpha = coverage(&tip, x, y);
            if alpha > 0.0 {
                let cell = Rect::from_min_max(point(x, y), point(x + 1, y + 1));
                mesh.add_colored_rect(cell, ink.gamma_multiply(alpha));
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_edges_show_progressively_more_partial_pixels() {
        let partial = AntiAlias::ALL.map(|level| {
            let tip = RoundTip::hard(level.edge());
            (0..SIDE * SIDE)
                .filter(|i| {
                    let alpha = coverage(&tip, i % SIDE, i / SIDE);
                    alpha > 0.0 && alpha < 1.0
                })
                .count()
        });
        assert_eq!(partial[0], 0);
        assert!(
            partial.windows(2).all(|pair| pair[0] < pair[1]),
            "{partial:?}"
        );
    }

    #[test]
    fn narrow_palette_exposes_four_named_buttons_and_respects_lock_and_eye() {
        use egui::accesskit::{Role, Toggled};
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let ctx = egui::Context::default();
        let mut rice = sue_rice::RiceSchema::new();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = sue_wm::Theme::from_rice(&rice);
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        let mut tick = 0;
        let id = "area-anti-aliasing";
        let mut frame =
            |value: &mut AntiAlias, hidden: &[String], enabled: bool, events: Vec<Event>| {
                tick += 1;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(112.0, 100.0))),
                    time: Some(tick as f64 / 60.0),
                    events,
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| {
                    Density::Compact.scope(ui, |ui| {
                        Rows::property(hidden, false, enabled, &theme).anti_aliasing(ui, id, value);
                    });
                });
                let mut cells = Vec::new();
                for (_, node) in &output
                    .platform_output
                    .accesskit_update
                    .as_ref()
                    .unwrap()
                    .nodes
                {
                    if node.role() == Role::RadioButton {
                        let bounds = node.bounds().unwrap();
                        cells.push((
                            node.label().unwrap().to_owned(),
                            node.toggled(),
                            pos2(
                                (bounds.x0 + bounds.x1) as f32 * 0.5,
                                (bounds.y0 + bounds.y1) as f32 * 0.5,
                            ),
                            node.is_disabled(),
                        ));
                    }
                }
                cells.sort_by(|a, b| a.2.x.total_cmp(&b.2.x));
                output.drop_without_applying_deltas();
                cells
            };
        let mut level = AntiAlias::Strong;
        let cells = frame(&mut level, &[], true, vec![]);
        assert_eq!(cells.len(), 4);
        for (cell, wanted) in cells.iter().zip(AntiAlias::ALL) {
            assert_eq!(cell.0, wanted.label());
            assert_eq!(cell.2.y, cells[0].2.y);
            assert!((0.0..112.0).contains(&cell.2.x));
            let press = |pressed| Event::PointerButton {
                pos: cell.2,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            for enabled in [false, true] {
                let before = level;
                let seen = frame(&mut level, &[], enabled, vec![Event::PointerMoved(cell.2)]);
                assert_eq!(seen.len(), 4);
                assert!(seen.iter().all(|item| item.3 != enabled));
                let _ = frame(&mut level, &[], enabled, vec![press(true)]);
                let _ = frame(&mut level, &[], enabled, vec![press(false)]);
                assert_eq!(level, if enabled { wanted } else { before });
            }
            let picked = frame(&mut level, &[], true, vec![]);
            let selected: Vec<_> = picked
                .iter()
                .filter(|c| c.1 == Some(Toggled::True))
                .collect();
            assert_eq!(selected.len(), 1);
            assert_eq!(selected[0].0, wanted.label());
        }
        assert!(frame(&mut level, &[id.to_owned()], true, vec![]).is_empty());
    }
}
