//! Painting inside a palette: color sets made of pictures, pictures
//! reduced to color sets, a color changed everywhere, and the Shade pen.

use super::super::paint_color::sets_file;
use super::*;

/// Dark to light reds, an empty cell, dark to light blues.
const RAMPS: &str = "#401018 #a02830 #f08070 - #102040 #3060b0 #90c0f0";
const REDS: [[u8; 3]; 3] = [[0x40, 0x10, 0x18], [0xa0, 0x28, 0x30], [0xf0, 0x80, 0x70]];
const BLUES: [[u8; 3]; 3] = [[0x10, 0x20, 0x40], [0x30, 0x60, 0xb0], [0x90, 0xc0, 0xf0]];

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

/// The set named `name` in the file: its cells as text.
fn kept_set(art: &Art, name: &str) -> Option<Vec<String>> {
    let text = sets_file(&art.paint);
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .find(|(found, _)| *found == name)
        .map(|(_, cells)| cells.split(' ').map(str::to_lowercase).collect())
}

/// Lets what runs in the background end.
fn rest(art: &mut Art) {
    for _ in 0..400 {
        art.paint.settle(1);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// A soft picture: two gradients over each other on the top layer.
fn soft(art: &mut Art) {
    art.color("#e03020");
    art.command("subtool.gradient.Main_to_Sub_Color");
    art.stroke(&[[1.0, 2.0], [30.0, 20.0]]);
    art.color("#2040c0");
    art.command("subtool.gradient.Drawing_Color_to_Transparent");
    art.stroke(&[[30.0, 2.0], [6.0, 20.0]]);
    rest(art);
}

#[test]
fn reduce_colors_leaves_only_colors_of_the_open_set_as_one_step() {
    let mut art = Art::with_set("pixel-reduce-set", 32, 24, RAMPS);
    soft(&mut art);
    assert!(shown(&art.pixels(art.top())).len() > 50, "a soft picture");
    let set = [REDS, BLUES].concat();
    for (way, name) in [
        ("None", "reduce-plain"),
        ("Pattern", "reduce-pattern"),
        ("Error diffusion", "reduce-diffusion"),
    ] {
        art.one_step(|art| {
            art.command("pixel.reduce");
            art.paint.click_text(way);
            art.paint.settle(3);
            art.paint
                .step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
            rest(art);
        });
        let pixels = art.pixels(art.top());
        let found = shown(&pixels);
        assert!(found.iter().all(|rgb| set.contains(rgb)), "{found:?}");
        assert!(found.len() >= 3, "{found:?}");
        art.shoot(name, &pixels);
        art.command("edit.undo");
    }
    // Within a selection, and nothing round it.
    let before = art.pixels(art.top());
    art.command("subtool.selection.Rectangle");
    art.stroke(&[[8.0, 6.0], [20.0, 18.0]]);
    art.command("pixel.reduce");
    art.paint
        .step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    rest(&mut art);
    let after = art.pixels(art.top());
    for (i, (pixel, was)) in after.iter().zip(&before).enumerate() {
        let (x, y) = (i % 32, i / 32);
        if (8..20).contains(&x) && (6..18).contains(&y) {
            assert!(set.contains(&[pixel[0], pixel[1], pixel[2]]), "{x}, {y}");
        } else {
            assert_eq!(pixel, was, "{x}, {y}");
        }
    }
}

#[test]
fn the_best_colors_hold_for_every_layer() {
    let mut art = Art::new("pixel-reduce-best", 32, 24);
    soft(&mut art);
    art.command("layer.new.raster_top");
    art.color("#20a040");
    art.command("subtool.gradient.Main_to_Sub_Color");
    art.stroke(&[[1.0, 2.0], [30.0, 20.0]]);
    rest(&mut art);
    let layers: Vec<_> = art.layers().iter().map(|info| info.id).collect();
    let raster = |art: &Art| -> Vec<Vec<[u8; 4]>> {
        layers[layers.len() - 2..]
            .iter()
            .map(|id| art.pixels(*id))
            .collect()
    };
    let (before, depth) = (raster(&art), art.depth());
    art.command("pixel.reduce");
    art.paint.click_text("Best colors");
    art.paint.click_text("Every layer and cel");
    art.paint.settle(3);
    art.paint
        .step(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    rest(&mut art);
    let after = raster(&art);
    let mut all = std::collections::BTreeSet::new();
    for (now, was) in after.iter().zip(&before) {
        assert!(now != was, "both layers changed");
        all.extend(shown(now));
    }
    assert!((8..=16).contains(&all.len()), "{} colors", all.len());
    assert_eq!(art.depth(), depth + 1, "one undo step");
    art.command("edit.undo");
    assert!(raster(&art) == before, "both are back");
    art.command("edit.redo");
    assert!(raster(&art) == after);
}

#[test]
fn a_color_set_is_made_of_a_layer_or_the_whole_picture() {
    let mut art = Art::new("pixel-set-from", 24, 16);
    art.command("subtool.pen.Pixel_pen");
    for (y, hex) in [(2.5, "#401018"), (4.5, "#f08070"), (6.5, "#a02830")] {
        art.color(hex);
        art.stroke(&[[2.5, y], [12.5, y]]);
    }
    art.command("layer.new.raster_top");
    art.color("#3060b0");
    art.stroke(&[[2.5, 9.5], [12.5, 9.5]]);
    let layer = art.layers().last().unwrap().name.clone();
    art.command("pixel.set_from_layer");
    rest(&mut art);
    assert_eq!(kept_set(&art, &layer).unwrap(), ["#3060b0"]);
    let depth = art.depth();
    art.command("pixel.set_from_picture");
    rest(&mut art);
    let name = art
        .arena()
        .get_by_id(art.picture())
        .unwrap()
        .name()
        .to_owned();
    // Hue by hue, each from dark to light.
    assert_eq!(
        kept_set(&art, &name).unwrap(),
        ["#401018", "#a02830", "#f08070", "#3060b0"]
    );
    assert_eq!(art.depth(), depth, "the picture is as it was");
}

#[test]
fn a_color_is_replaced_in_every_layer_as_one_step() {
    let mut art = Art::new("pixel-replace", 24, 16);
    art.command("subtool.pen.Pixel_pen");
    art.color("#a02830");
    art.stroke(&[[2.5, 2.5], [12.5, 2.5]]);
    art.command("layer.new.raster_top");
    art.stroke(&[[2.5, 6.5], [12.5, 6.5]]);
    art.color("#a02831");
    art.stroke(&[[2.5, 9.5], [12.5, 9.5]]);
    art.color("#a02830");
    let layers: Vec<_> = art.layers().iter().map(|info| info.id).collect();
    let two = [layers[layers.len() - 2], layers[layers.len() - 1]];
    let (before, depth) = (two.map(|id| art.pixels(id)), art.depth());
    // The sub color is white.
    art.command("pixel.replace_everywhere");
    rest(&mut art);
    let after = two.map(|id| art.pixels(id));
    assert_eq!(shown(&after[0]), [[255; 3]].into());
    assert_eq!(
        shown(&after[1]),
        [[255; 3], [0xa0, 0x28, 0x31]].into(),
        "only that very color"
    );
    assert_eq!(art.depth(), depth + 1, "one undo step");
    art.command("edit.undo");
    assert!(two.map(|id| art.pixels(id)) == before);
    art.command("edit.redo");
    assert!(two.map(|id| art.pixels(id)) == after);
}

#[test]
fn a_color_is_replaced_on_every_cel_shown_or_not() {
    let mut art = Art::new("pixel-replace-cels", 24, 16);
    art.command("subtool.pen.Pixel_pen");
    art.color("#a02830");
    let old = [0xa0, 0x28, 0x30];
    for y in [3.5, 9.5] {
        art.command("anim.cel.new");
        art.fit();
        art.stroke(&[[2.5, y], [12.5, y]]);
        for _ in 0..3 {
            art.command("anim.next");
        }
    }
    let layers = art.layers();
    let cels: Vec<_> = layers
        .iter()
        .filter(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .filter(|info| !sue_paint::doc::is_folder(art.arena(), info.id))
        .map(|info| info.id)
        .filter(|id| shown(&art.pixels(*id)).contains(&old))
        .collect();
    assert_eq!(cels.len(), 2, "a line on each cel");
    let look = |art: &Art| cels.iter().map(|id| art.pixels(*id)).collect::<Vec<_>>();
    let (before, depth) = (look(&art), art.depth());
    art.command("pixel.replace_everywhere");
    rest(&mut art);
    let after = look(&art);
    assert!(
        after
            .iter()
            .all(|pixels| shown(pixels) == [[255; 3]].into())
    );
    assert_eq!(art.depth(), depth + 1, "one undo step");
    art.command("edit.undo");
    assert!(look(&art) == before);
    art.command("edit.redo");
    assert!(look(&art) == after);
}

#[test]
fn the_shade_pen_goes_one_step_up_or_down_the_ramp_once_a_stroke() {
    let mut art = Art::with_set("pixel-shade", 24, 16, RAMPS);
    art.color("#401018");
    art.command("subtool.fill.Pixel_fill");
    art.stroke(&[[3.0, 3.0]]);
    art.command("subtool.pen.Shade_pen");
    let at = |art: &Art, x: usize, y: usize| {
        let [r, g, b, _] = art.pixels(art.top())[y * 24 + x];
        [r, g, b]
    };
    // There and back over the same pixels: one step.
    art.one_step(|art| art.stroke(&[[4.0, 8.0], [18.0, 8.0], [4.0, 8.0]]));
    assert_eq!(at(&art, 10, 8), REDS[1]);
    assert_eq!(at(&art, 10, 2), REDS[0]);
    art.one_step(|art| art.stroke(&[[10.0, 8.0], [18.0, 8.0]]));
    assert_eq!(at(&art, 14, 8), REDS[2]);
    assert_eq!(at(&art, 5, 8), REDS[1]);
    art.shoot("shade-pen", &art.pixels(art.top()));
    // The lightest stays: the blues are another ramp.
    art.stroke(&[[12.0, 8.0], [18.0, 8.0]]);
    assert_eq!(at(&art, 15, 8), REDS[2]);
    let found = shown(&art.pixels(art.top()));
    assert!(found.iter().all(|rgb| REDS.contains(rgb)), "{found:?}");
    // With the sub color down again.
    art.command("color.swap");
    art.one_step(|art| art.stroke(&[[12.0, 8.0], [18.0, 8.0]]));
    assert_eq!(at(&art, 15, 8), REDS[1]);
    // A color the set does not have, and clear pixels, stay.
    art.command("color.swap");
    art.command("layer.new.raster_top");
    let depth = art.depth();
    art.stroke(&[[4.0, 8.0], [18.0, 8.0]]);
    assert!(art.pixels(art.top()).iter().all(|pixel| pixel[3] == 0));
    assert!(art.depth() <= depth + 1);
}
