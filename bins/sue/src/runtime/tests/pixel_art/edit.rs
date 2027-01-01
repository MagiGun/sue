//! Edit, Pixel Art: the outline and the whole multiples, the turned
//! selection, and the arrow keys.

use egui::{Key, Modifiers};

use super::*;

/// The colors `pixels` show; a half transparent one fails.
fn shown(pixels: &[[u8; 4]]) -> std::collections::BTreeSet<[u8; 3]> {
    pixels
        .iter()
        .filter(|pixel| pixel[3] > 0)
        .map(|[r, g, b, a]| {
            assert_eq!(*a, 255, "a soft pixel");
            [*r, *g, *b]
        })
        .collect()
}

fn rest(art: &mut Art) {
    for _ in 0..200 {
        art.paint.settle(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A red disc on the top layer with a blue line across.
fn disc(art: &mut Art) {
    disc_at(art, 0.0);
}

/// [`disc`], `by` pixels further right and down.
fn disc_at(art: &mut Art, by: f32) {
    art.command("subtool.figure.Pixel_ellipse");
    art.color("#a02830");
    art.stroke(&[[8.5 + by, 6.5 + by], [20.5 + by, 18.5 + by]]);
    art.command("subtool.fill.Pixel_fill");
    art.stroke(&[[14.5 + by, 12.5 + by]]);
    art.command("subtool.pen.Pixel_pen");
    art.color("#3060b0");
    art.stroke(&[[9.5 + by, 12.5 + by], [19.5 + by, 12.5 + by]]);
}

const RED: [u8; 3] = [0xa0, 0x28, 0x30];
const BLUE: [u8; 3] = [0x30, 0x60, 0xb0];

#[test]
fn an_outline_lies_round_the_drawing_in_the_main_color_as_one_step() {
    let mut art = Art::new("pixel-outline", 32, 24);
    disc(&mut art);
    art.color("#000000");
    let before = art.pixels(art.top());
    art.one_step(|art| {
        art.command("pixel.outline");
        art.paint.step(vec![key(Key::Enter, Modifiers::NONE)]);
        rest(art);
    });
    let after = art.pixels(art.top());
    for i in 0..after.len() {
        let (x, y) = (i % 32, i / 32);
        let drawn = |x: usize, y: usize| before[y * 32 + x][3] > 0;
        let beside = !drawn(x, y)
            && ((x > 0 && drawn(x - 1, y))
                || (x < 31 && drawn(x + 1, y))
                || (y > 0 && drawn(x, y - 1))
                || (y < 23 && drawn(x, y + 1)));
        let want = if beside { [0, 0, 0, 255] } else { before[i] };
        assert_eq!(after[i], want, "{x}, {y}");
    }
    art.shoot("outline", &after);
}

#[test]
fn a_picture_is_enlarged_with_every_pixel_a_block() {
    let mut art = Art::new("pixel-enlarge", 32, 24);
    disc(&mut art);
    let before = art.pixels(art.top());
    let depth = art.depth();
    art.command("pixel.enlarge_3");
    assert_eq!(art.depth(), depth + 1, "one undo step");
    art.size = [96, 72];
    let after = art.pixels(art.top());
    assert_eq!(after.len(), 96 * 72);
    for (i, pixel) in after.iter().enumerate() {
        assert_eq!(*pixel, before[i / 96 / 3 * 32 + i % 96 / 3], "{i}");
    }
    art.command("edit.undo");
    art.size = [32, 24];
    assert!(art.pixels(art.top()) == before);
    art.command("edit.redo");
    art.size = [96, 72];
    assert!(art.pixels(art.top()) == after);
}

#[test]
fn a_selection_is_enlarged_in_hard_pixels() {
    let mut art = Art::new("pixel-enlarge-part", 48, 40);
    disc_at(&mut art, 10.0);
    let count = |pixels: &[[u8; 4]]| pixels.iter().filter(|pixel| pixel[3] > 0).count();
    let before = art.pixels(art.top());
    art.command("subtool.selection.Rectangle");
    art.stroke(&[[18.0, 16.0], [31.0, 29.0]]);
    art.one_step(|art| {
        art.command("pixel.enlarge_2");
        rest(art);
    });
    let twice = art.pixels(art.top());
    assert_eq!(count(&twice), 4 * count(&before));
    assert_eq!(shown(&twice), [RED, BLUE].into());
    art.shoot("enlarged-part", &twice);
}

#[test]
fn the_arrow_keys_move_by_a_pixel_and_with_shift_by_ten() {
    let mut art = Art::new("pixel-nudge", 48, 40);
    disc(&mut art);
    let before = art.pixels(art.top());
    let at = |pixels: &[[u8; 4]], dx: i64, dy: i64| -> Vec<[u8; 4]> {
        (0..40_i64)
            .flat_map(|y| (0..48_i64).map(move |x| (x - dx, y - dy)))
            .map(|(x, y)| {
                if (0..48).contains(&x) && (0..40).contains(&y) {
                    pixels[(y * 48 + x) as usize]
                } else {
                    [0; 4]
                }
            })
            .collect()
    };
    let press = |art: &mut Art, key_: Key, modifiers: Modifiers| {
        art.paint.step(vec![key(key_, modifiers)]);
        rest(art);
    };
    // With a pen in hand they do nothing.
    press(&mut art, Key::ArrowRight, Modifiers::NONE);
    assert_eq!(art.offset(art.top()), [0, 0]);
    // The whole layer.
    art.command("tool.move_layer");
    art.one_step(|art| press(art, Key::ArrowRight, Modifiers::NONE));
    art.one_step(|art| press(art, Key::ArrowDown, Modifiers::SHIFT));
    assert_eq!(art.offset(art.top()), [1, 10]);
    assert!(art.pixels(art.top()) == at(&before, 1, 10));
    press(&mut art, Key::ArrowUp, Modifiers::SHIFT);
    press(&mut art, Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(art.offset(art.top()), [0, 0]);
    // What is selected of it, and the selection with it.
    art.command("select.all");
    art.one_step(|art| press(art, Key::ArrowRight, Modifiers::NONE));
    art.one_step(|art| press(art, Key::ArrowDown, Modifiers::NONE));
    assert_eq!(art.offset(art.top()), [0, 0]);
    assert!(art.pixels(art.top()) == at(&before, 1, 1));
}

#[test]
fn a_part_turned_as_pixel_art_keeps_its_colors_and_hard_pixels() {
    use super::super::p6_tools_a::{choose, click_named, named, scroll_tool_property, step_told};
    let mut art = Art::new("pixel-turned", 48, 40);
    disc(&mut art);
    let before = art.pixels(art.top());
    art.one_step(|art| {
        let paint = &mut art.paint;
        paint.command("edit.transform.scale");
        paint.settle(3);
        paint.click_text("Tool Property");
        scroll_tool_property(paint, -600.0);
        choose(paint, "Interpolation", "Pixel art");
        scroll_tool_property(paint, 600.0);
        assert!(named(paint, "Scale W").is_some());
        let mut angles: Vec<egui::Rect> = step_told(paint, Vec::new(), Modifiers::NONE)
            .into_iter()
            .filter(|(label, rect)| label == "Angle" && rect.width() > rect.height() * 1.5)
            .map(|(_, rect)| rect)
            .collect();
        angles.sort_by(|a, b| a.left().total_cmp(&b.left()));
        super::super::paint_anim::type_into(paint, angles[0], "30");
        click_named(paint, "OK");
        rest(art);
    });
    let after = art.pixels(art.top());
    assert_eq!(shown(&after), [RED, BLUE].into());
    let of = |pixels: &[[u8; 4]], rgb: [u8; 3]| {
        pixels
            .iter()
            .filter(|pixel| pixel[3] > 0 && pixel[..3] == rgb)
            .count() as i32
    };
    // As much red as there was, and the line whole: as long as before, a
    // pixel in every column it passes.
    assert!((of(&after, RED) - of(&before, RED)).abs() <= 8);
    assert!((9..=14).contains(&of(&after, BLUE)), "{}", of(&after, BLUE));
    art.shoot("turned-before", &before);
    art.shoot("turned", &after);
}
