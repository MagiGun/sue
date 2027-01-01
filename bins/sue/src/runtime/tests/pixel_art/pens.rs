//! The Pixel sub tools of Pen and Eraser.

use super::*;

const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

fn art(tag: &str) -> Art {
    let mut art = Art::new(tag, 24, 16);
    art.command("subtool.pen.Pixel_pen");
    art
}

/// `rows` from column `x0` and row `y0` on, `w` by `h`.
fn part(rows: &[String], [x0, y0]: [usize; 2], [w, h]: [usize; 2]) -> Vec<String> {
    rows[y0..y0 + h]
        .iter()
        .map(|row| row[x0..x0 + w].to_owned())
        .collect()
}

#[test]
fn the_pixel_pen_draws_whole_pixels_and_one_undo_step() {
    let mut art = art("pixel-pen");
    art.one_step(|art| art.stroke(&[[3.5, 3.5], [11.5, 7.5]]));
    assert_eq!(
        part(&art.ink(), [2, 2], [11, 7]),
        [
            "...........",
            ".#.........",
            "..##.......",
            "....##.....",
            "......##...",
            "........##.",
            "...........",
        ]
    );
    art.shoot("pen-line", &art.pixels(art.top()));
    // A tap is one pixel wherever in it the pen lands.
    art.command("edit.clear");
    art.stroke(&[[5.1, 9.9]]);
    let ink = art.ink();
    assert_eq!(ink.concat().matches('#').count(), 1);
    assert_eq!(&ink[9][5..6], "#");
}

#[test]
fn a_bigger_tip_grows_by_whole_pixels() {
    let mut art = art("pixel-sizes");
    for size in 1..=4 {
        art.stroke(&[[12.0, 8.0]]);
        let ink = art.ink().concat().matches('#').count();
        assert_eq!(ink, size * size, "{size} pixels wide");
        art.command("edit.undo");
        // ] makes the brush a pixel wider.
        art.paint
            .step(vec![key(egui::Key::CloseBracket, egui::Modifiers::NONE)]);
    }
}

#[test]
fn shift_draws_straight_lines_with_even_steps() {
    let mut art = art("pixel-shift");
    // From the press to the lift, whatever way between.
    art.drag(&[[2.2, 2.9], [9.0, 12.0], [14.8, 5.1]], SHIFT);
    let steps = part(&art.ink(), [2, 2], [13, 4]);
    assert_eq!(
        steps,
        [
            "##...........",
            "..####.......",
            "......####...",
            "..........###",
        ]
    );
    // A click draws on from where that line ended, and one more from there.
    art.one_step(|art| art.drag(&[[14.1, 13.9]], SHIFT));
    let ink = art.ink();
    for (y, row) in ink.iter().enumerate().take(14).skip(6) {
        assert_eq!(&row[14..15], "#", "down to the click, row {y}");
    }
    art.drag(&[[2.5, 13.5]], SHIFT);
    assert_eq!(&art.ink()[13][2..15], "#############");
    art.shoot("shift-lines", &art.pixels(art.top()));
}

#[test]
fn a_selection_and_locked_transparency_hold_the_pen() {
    let mut art = art("pixel-held");
    art.command("subtool.selection.Rectangle");
    art.stroke(&[[4.0, 4.0], [10.0, 10.0]]);
    art.command("subtool.pen.Pixel_pen");
    art.one_step(|art| art.stroke(&[[1.5, 6.5], [20.5, 6.5]]));
    assert_eq!(art.ink()[6], "....######..............");
    art.command("select.none");
    art.command("layer.toggle.lock_alpha");
    let before = art.ink();
    art.command("color.swap");
    art.one_step(|art| art.stroke(&[[1.5, 6.5], [20.5, 6.5]]));
    assert_eq!(art.ink(), before, "clear pixels stay clear");
}

#[test]
fn the_pixel_eraser_and_a_vector_layer() {
    let mut art = art("pixel-eraser");
    art.stroke(&[[2.5, 5.5], [20.5, 5.5]]);
    art.command("subtool.eraser.Pixel_eraser");
    art.one_step(|art| art.stroke(&[[8.5, 2.5], [8.5, 9.5]]));
    assert_eq!(art.ink()[5], "..######.############...");
    // A vector layer keeps the line, and paints the same whole pixels.
    art.command("layer.new.vector");
    art.command("subtool.pen.Pixel_pen");
    art.one_step(|art| art.stroke(&[[3.5, 3.5], [11.5, 7.5]]));
    let ink = art.ink();
    assert_eq!(&ink[3][2..13], ".#.........");
    assert_eq!(&ink[7][2..13], "........##.");
}

#[test]
fn a_symmetry_ruler_mirrors_pixel_for_pixel() {
    let mut art = art("pixel-mirror");
    art.command("layer.ruler.symmetry");
    art.command("subtool.pen.Pixel_pen");
    art.one_step(|art| art.stroke(&[[3.2, 2.1], [6.9, 9.3], [1.4, 12.8]]));
    let ink = art.ink();
    for row in &ink {
        let back: String = row.chars().rev().collect();
        assert_eq!(*row, back, "{ink:#?}");
    }
    art.shoot("mirror", &art.pixels(art.top()));
}

#[test]
fn a_symmetry_ruler_mirrors_pixel_lines_of_a_vector_layer() {
    let mut art = art("pixel-mirror-vector");
    art.command("layer.ruler.symmetry");
    art.command("layer.new.vector");
    art.command("subtool.pen.Pixel_pen");
    art.stroke(&[[3.2, 2.1], [6.9, 9.3], [1.4, 12.8]]);
    let ink = art.ink();
    assert!(ink.iter().any(|row| row.contains('#')));
    for row in &ink {
        let back: String = row.chars().rev().collect();
        assert_eq!(*row, back, "{ink:#?}");
    }
}
