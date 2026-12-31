//! `SUE_SNAPSHOT_ONLY=crisp`: the lines of a vector layer seen at 300 %
//! and 800 %, as the picture's own pixels (`-off`) and with View, Sharp
//! Vector Lines (`-on`): composited on the processor, on the graphics
//! card (`display.gpu_compositing`), and on a picture so large that only
//! a window of it is kept. Then turned and turned over, and without
//! paper, over the checkerboard.

use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, vec2};
use sue_rice::RiceValue;

use super::super::Tour;

const SETTING: &str = "sue_paint.sharp_vector_lines";

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    for (name, card, size) in [
        ("cpu", "off", [1600, 1200]),
        ("gpu", "on", [1600, 1200]),
        ("large", "off", [5600, 4200]),
    ] {
        tour.set(sue_paint::GPU_COMPOSITING, RiceValue::Text(card.to_owned()));
        tour.runtime
            .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                sue_paint::sample_picture(cx, size[0], size[1])
            });
        super::open_paint(tour);
        tour.settle();
        tour.paint_command("layer.new.vector");
        tour.paint_command("subtool.pen.G-pen");
        tour.paint_command("view.actual");
        tour.settle();
        let middle = tour.camera.layout_rect().center() + vec2(-20.0, -60.0);
        for index in 0..7 {
            draw(tour, middle, index);
        }
        // Lines under other layers, and see through.
        tour.paint_command("layer.new.vector");
        tour.settle();
        for index in 7..10 {
            draw(tour, middle, index);
        }
        tour.paint_command("edit.deselect");
        for zoom in [3.0, 8.0] {
            tour.paint_command("view.actual");
            tour.settle();
            tour.camera
                .input
                .push(vec![Event::PointerMoved(middle), Event::Zoom(zoom)]);
            tour.settle();
            for (word, on) in [("off", false), ("on", true)] {
                tour.set(SETTING, RiceValue::Bool(on));
                rest(tour);
                tour.shoot(&format!("crisp-{name}-{}-{word}", zoom * 100.0))?;
            }
        }
        println!("{name}: {}", sue_paint::canvas_compositing());
        if name == "cpu" {
            for command in ["view.flip_h", "view.rotate_right", "view.paper"] {
                tour.paint_command(command);
                rest(tour);
                tour.shoot(&format!("crisp-{name}-{}", command.replace('.', "-")))?;
            }
            for command in ["view.paper", "view.flip_h", "view.rotate_reset"] {
                tour.paint_command(command);
            }
        }
    }
    Ok(())
}

/// Lets the view rest until the lines have been painted: by the clock, as
/// other threads do it.
pub(super) fn rest(tour: &mut Tour<'_>) {
    for _ in 0..150 {
        let output = tour.camera.frame(&mut tour.runtime);
        tour.camera.painter.apply_textures(output.textures_delta);
        std::thread::sleep(Duration::from_millis(6));
    }
}

/// Draws a curve with the pen, one frame a move.
fn draw(tour: &mut Tour<'_>, middle: Pos2, index: usize) {
    let turn = index as f32 * 0.7;
    let points: Vec<Pos2> = (0..=70)
        .map(|step| {
            let t = step as f32 / 70.0;
            let far = 26.0 + 70.0 * t;
            let angle = turn + t * 4.2;
            middle + vec2(far * angle.cos(), far * 0.8 * angle.sin())
        })
        .collect();
    stroke(tour, points);
}

/// A stroke of the pen through `points`.
pub(super) fn stroke(tour: &mut Tour<'_>, points: Vec<Pos2>) {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(points[0])]);
    input.push(vec![button(points[0], true)]);
    input.extend(points[1..].iter().map(|at| vec![Event::PointerMoved(*at)]));
    input.push(vec![button(points[points.len() - 1], false)]);
    rest(tour);
}
