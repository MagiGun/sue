//! The Figure tool, the fills and the selection tools with anti-aliasing
//! off: whole pixels, symmetric, no doubled corners.

use super::*;

const PLAIN: egui::Modifiers = egui::Modifiers::NONE;
const SHIFT: egui::Modifiers = egui::Modifiers::SHIFT;

/// Each row read backward.
fn mirrored(rows: &[String]) -> Vec<String> {
    rows.iter().map(|row| row.chars().rev().collect()).collect()
}

#[test]
fn figures_are_whole_pixels_and_symmetric() {
    let mut art = Art::new("pixel-figures", 24, 16);
    art.command("subtool.figure.Pixel_ellipse");
    // From pixel 2, 1 to pixel 21, 14: the middle of the picture.
    art.one_step(|art| art.stroke(&[[2.3, 1.8], [21.6, 14.2]]));
    let ring = art.ink();
    assert_eq!(ring, mirrored(&ring));
    assert!(ring[1].contains('#') && ring[14].contains('#'));
    assert!(!ring[0].contains('#') && !ring[15].contains('#'));
    for y in 1..15 {
        for x in 1..23 {
            let on = |x: usize, y: usize| &ring[y][x..=x] == "#";
            let corner =
                on(x, y) && (on(x - 1, y) || on(x + 1, y)) && (on(x, y - 1) || on(x, y + 1));
            assert!(!corner, "no doubled corner at {x}, {y}: {ring:#?}");
        }
    }
    art.shoot("ellipse", &art.pixels(art.top()));
    art.command("edit.clear");
    art.command("subtool.figure.Pixel_rectangle");
    art.one_step(|art| art.stroke(&[[20.2, 12.9], [3.9, 3.1]]));
    let ink = art.ink();
    assert_eq!(ink[3], format!("...{}...", "#".repeat(18)));
    assert_eq!(ink[8], format!("...#{}#...", ".".repeat(16)));
    assert_eq!(ink[12], ink[3]);
    assert_eq!(ink.concat().matches('#').count(), 2 * 18 + 2 * 8);
}

#[test]
fn a_line_with_shift_has_the_same_steps_all_along() {
    let mut art = Art::new("pixel-figure-line", 24, 16);
    art.command("subtool.figure.Pixel_line");
    art.one_step(|art| art.drag(&[[2.2, 3.4], [19.0, 11.0]], SHIFT));
    let ink = art.ink();
    let first = ink.iter().position(|row| row.contains('#')).unwrap();
    assert_eq!(first, 3);
    for (step, row) in ink[3..]
        .iter()
        .take_while(|row| row.contains('#'))
        .enumerate()
    {
        let at = row.find('#').unwrap();
        assert_eq!(at, 2 + step * 2, "{ink:#?}");
        assert_eq!(row.matches('#').count(), 2, "{ink:#?}");
    }
    art.shoot("line-two-to-one", &art.pixels(art.top()));
    // Without Shift it ends where the pointer does.
    art.command("edit.clear");
    art.drag(&[[2.2, 3.4], [19.0, 11.0]], PLAIN);
    let ink = art.ink();
    assert_eq!(&ink[3][2..3], "#");
    assert_eq!(&ink[11][19..20], "#");
    assert_eq!(ink.concat().matches('#').count(), 18, "one a column");
}

#[test]
fn a_curve_bends_through_whole_pixels() {
    let mut art = Art::new("pixel-curve", 24, 16);
    art.command("subtool.figure.Pixel_curve");
    art.stroke(&[[2.5, 12.5], [21.5, 12.5]]);
    art.one_step(|art| art.stroke(&[[12.0, 3.5]]));
    let ink = art.ink();
    assert!(ink.concat().matches('#').count() >= 20);
    for y in 1..15 {
        for x in 1..23 {
            let on = |x: usize, y: usize| &ink[y][x..=x] == "#";
            assert!(
                !(on(x, y) && (on(x - 1, y) || on(x + 1, y)) && (on(x, y - 1) || on(x, y + 1))),
                "no doubled corner at {x}, {y}: {ink:#?}"
            );
        }
    }
    art.shoot("curve", &art.pixels(art.top()));
}

#[test]
fn a_figure_on_a_vector_layer_lays_the_same_pixels() {
    for (name, from, to) in [
        ("Pixel_line", [2.5, 3.5], [20.5, 9.5]),
        ("Pixel_rectangle", [2.5, 3.5], [20.5, 9.5]),
    ] {
        let mut art = Art::new("pixel-figure-vector", 24, 16);
        art.command(&format!("subtool.figure.{name}"));
        art.stroke(&[from, to]);
        let raster = art.ink();
        art.command("layer.new.vector");
        art.one_step(|art| art.stroke(&[from, to]));
        assert_eq!(art.ink(), raster, "{name}");
    }
}

#[test]
fn fills_and_selections_leave_no_soft_pixel() {
    let mut art = Art::new("pixel-fill", 24, 16);
    art.command("subtool.figure.Pixel_ellipse");
    art.stroke(&[[2.3, 1.8], [21.6, 14.2]]);
    let ring = art.ink();
    // The bucket fills up to the line and leaves the line alone.
    art.command("subtool.fill.Pixel_fill");
    art.command("color.swap");
    let line = art.pixels(art.top());
    art.one_step(|art| art.stroke(&[[12.5, 8.5]]));
    let full = art.ink();
    let pixels = art.pixels(art.top());
    for (i, (before, now)) in line.iter().zip(&pixels).enumerate() {
        let (x, y) = (i % 24, i / 24);
        if before[3] == 255 {
            assert_eq!(before, now, "the line stays at {x}, {y}");
        }
        let inside = ring[y][..=x].contains('#') && ring[y][x..].contains('#');
        assert_eq!(&full[y][x..=x] == "#", inside, "at {x}, {y}");
    }
    art.shoot("fill", &pixels);
    // Lasso fill and a lasso selection.
    art.command("edit.clear");
    art.command("subtool.figure.Lasso_fill");
    art.one_step(|art| art.stroke(&[[3.2, 3.7], [18.8, 2.1], [14.4, 13.3], [4.0, 9.0]]));
    assert!(art.ink().concat().contains('#'));
    art.command("edit.clear");
    for tool in ["Rectangle", "Ellipse", "Lasso"] {
        art.command(&format!("subtool.selection.{tool}"));
        art.stroke(&[[3.2, 3.7], [18.8, 4.1], [17.4, 13.3]]);
        art.one_step(|art| art.command("edit.fill"));
        assert!(art.ink().concat().contains('#'), "{tool}");
        art.command("select.none");
        art.command("edit.clear");
    }
}

#[test]
fn a_selection_holds_one_pixel() {
    let mut art = Art::new("pixel-select-one", 24, 16);
    art.command("subtool.selection.Rectangle");
    art.stroke(&[[5.1, 6.2], [5.9, 6.9]]);
    art.command("edit.fill");
    let ink = art.ink();
    assert_eq!(ink.concat().matches('#').count(), 1, "{ink:#?}");
    assert_eq!(&ink[6][5..6], "#");
    // Wherever in the pixel the drag went.
    art.command("edit.clear");
    art.command("select.none");
    art.command("subtool.selection.Ellipse");
    art.stroke(&[[9.6, 2.7], [9.8, 2.9]]);
    art.command("edit.fill");
    let ink = art.ink();
    assert_eq!(ink.concat().matches('#').count(), 1, "{ink:#?}");
    assert_eq!(&ink[2][9..10], "#");
    // A click still lets go of it.
    art.stroke(&[[12.0, 2.0]]);
    art.command("edit.fill");
    assert_eq!(art.ink().concat().matches('#').count(), 24 * 16);
}
