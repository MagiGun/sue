//! View, Tiled: what leaves the picture on one side comes in at the
//! other.

use super::*;

/// The clear and the drawn pixels of a layer `w` across as rows.
fn rows(pixels: &[[u8; 4]], w: usize) -> Vec<String> {
    pixels
        .chunks(w)
        .map(|row| {
            row.iter()
                .map(|pixel| match pixel[3] {
                    0 => '.',
                    255 => '#',
                    a => panic!("a soft pixel, {a}"),
                })
                .collect()
        })
        .collect()
}

/// `big` (three by three pictures of `w` by `h`, drawn without tiles)
/// laid over each other.
fn wrapped(big: &[[u8; 4]], [w, h]: [usize; 2]) -> Vec<[u8; 4]> {
    let mut out = vec![[0; 4]; w * h];
    for (i, pixel) in big.iter().enumerate() {
        let (x, y) = (i % (w * 3) % w, i / (w * 3) % h);
        if pixel[3] > 0 {
            out[y * w + x] = *pixel;
        }
    }
    out
}

#[test]
fn a_stroke_over_the_side_comes_in_at_the_other_as_one_step() {
    // Slanted strokes over the right side, a corner, and the top.
    let paths: [&[[f32; 2]]; 3] = [
        &[[20.5, 6.5], [36.5, 11.5]],
        &[[28.5, 20.5], [38.5, 28.5]],
        &[[8.5, 5.5], [12.5, -6.5], [18.5, -4.5]],
    ];
    for pen in ["Pixel_pen", "Pixel_eraser", "Dither_pen"] {
        for path in paths {
            let mut art = Art::new("pixel-tiled-stroke", 32, 24);
            art.step_back();
            let mut big = Art::new("pixel-tiled-big", 96, 72);
            let command = if pen == "Pixel_eraser" {
                for art in [&mut art, &mut big] {
                    art.command("edit.fill");
                }
                format!("subtool.eraser.{pen}")
            } else {
                format!("subtool.pen.{pen}")
            };
            art.command("view.tiled_both");
            art.command(&command);
            big.command(&command);
            art.one_step(|art| art.stroke(path));
            let moved: Vec<[f32; 2]> = path.iter().map(|[x, y]| [x + 32.0, y + 24.0]).collect();
            big.stroke(&moved);
            let (got, all) = (art.pixels(art.top()), big.pixels(big.top()));
            if pen == "Pixel_eraser" {
                let gone = |pixels: &[[u8; 4]]| -> Vec<[u8; 4]> {
                    pixels
                        .iter()
                        .map(|pixel| [0, 0, 0, 255 - pixel[3]])
                        .collect()
                };
                assert_eq!(
                    rows(&gone(&got), 32),
                    rows(&wrapped(&gone(&all), [32, 24]), 32)
                );
            } else {
                assert!(got.iter().any(|pixel| pixel[3] > 0));
                assert_eq!(rows(&got, 32), rows(&wrapped(&all, [32, 24]), 32), "{pen}");
            }
        }
    }
}

#[test]
fn a_stroke_outside_the_picture_draws_in_it_when_tiled() {
    let mut art = Art::new("pixel-tiled-outside", 32, 24);
    art.step_back();
    art.command("subtool.pen.Pixel_pen");
    let depth = art.depth();
    art.stroke(&[[34.5, 5.5], [40.5, 5.5]]);
    assert!(art.pixels(art.top()).iter().all(|pixel| pixel[3] == 0));
    assert!(art.depth() <= depth + 1);
    art.command("view.tiled_across");
    art.one_step(|art| art.stroke(&[[34.5, 5.5], [40.5, 5.5]]));
    let drawn = rows(&art.pixels(art.top()), 32);
    assert_eq!(drawn[5], format!("..#######{}", ".".repeat(23)));
    // Across only: nothing comes in at the top.
    art.stroke(&[[4.5, -3.5], [9.5, -3.5]]);
    assert_eq!(rows(&art.pixels(art.top()), 32), drawn);
    art.command("view.tiled_across");
    art.stroke(&[[34.5, 9.5], [40.5, 9.5]]);
    assert_eq!(rows(&art.pixels(art.top()), 32), drawn, "off again");
}

#[test]
fn a_shift_line_over_the_side_goes_on_from_the_stroke_before() {
    let mut art = Art::new("pixel-tiled-shift", 32, 24);
    art.step_back();
    art.command("subtool.pen.Pixel_pen");
    art.command("view.tiled_across");
    art.stroke(&[[30.5, 5.5], [36.5, 5.5]]);
    art.one_step(|art| art.drag(&[[36.5, 12.5]], egui::Modifiers::SHIFT));
    let drawn = rows(&art.pixels(art.top()), 32);
    assert_eq!(drawn[5], format!("#####{}##", ".".repeat(25)));
    for row in &drawn[6..=12] {
        assert_eq!(*row, format!("....#{}", ".".repeat(27)));
    }
}

#[test]
fn a_fill_runs_on_through_the_sides() {
    let mut art = Art::new("pixel-tiled-fill", 24, 16);
    art.step_back();
    art.command("subtool.pen.Pixel_pen");
    // Two walls: without tiles the middle is shut off from the sides.
    art.stroke(&[[6.5, -2.5], [6.5, 18.5]]);
    art.stroke(&[[17.5, -2.5], [17.5, 18.5]]);
    art.command("subtool.fill.Pixel_fill");
    art.command("view.tiled_across");
    art.one_step(|art| art.stroke(&[[2.5, 8.5]]));
    let row = format!("{}{}{}", "#".repeat(7), ".".repeat(10), "#".repeat(7));
    assert!(
        rows(&art.pixels(art.top()), 24)
            .iter()
            .all(|got| *got == row)
    );
}

#[test]
fn a_figure_over_a_corner_comes_in_at_all_four() {
    let mut art = Art::new("pixel-tiled-figure", 32, 24);
    art.step_back();
    art.command("view.tiled_both");
    art.command("subtool.figure.Pixel_ellipse");
    art.one_step(|art| art.stroke(&[[-5.5, -4.5], [5.5, 4.5]]));
    let got = art.pixels(art.top());
    let mut big = Art::new("pixel-tiled-figure-big", 96, 72);
    big.command("subtool.figure.Pixel_ellipse");
    big.stroke(&[[26.5, 19.5], [37.5, 28.5]]);
    assert_eq!(
        rows(&got, 32),
        rows(&wrapped(&big.pixels(big.top()), [32, 24]), 32)
    );
    art.shoot("tiled-figure", &got);
}
