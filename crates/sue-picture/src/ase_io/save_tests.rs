//! What is saved is what was opened, field by field, and what the format
//! has nothing like is drawn and told.

use super::tests::{named_layer, opened, shown};
use super::*;
use sue_core::ReversibleTransaction;
use sue_core::txn::SetProperty;
use sue_io::ase::{Mode, read, testkit};

/// The picture as a file that was written and read again.
fn saved(arena: &Arena, picture: EntityId, colors: Option<&Colors>) -> (Ase, Saved) {
    let (bytes, saved) = encode(arena, picture, colors).unwrap();
    (read(&bytes).unwrap(), saved)
}

/// The palette of `ase` as the Color Set that Sue makes of it.
fn set_of(ase: &Ase) -> Vec<Option<([u8; 3], String)>> {
    let clear = (ase.mode == Mode::Indexed).then_some(usize::from(ase.clear));
    let mut cells: Vec<_> = ase
        .palette
        .iter()
        .enumerate()
        .map(|(at, swatch)| {
            let [r, g, b, alpha] = swatch.rgba;
            (alpha > 0 && Some(at) != clear).then(|| ([r, g, b], swatch.name.clone()))
        })
        .collect();
    while cells.last() == Some(&None) {
        cells.pop();
    }
    cells
}

#[test]
fn what_was_opened_is_saved_the_same() {
    for depth in [32, 16, 8] {
        for own_set in [false, true] {
            let first = read(&testkit::sprite(depth)).unwrap();
            let (arena, picture, _, _) = opened(&first);
            let set = set_of(&first);
            let (again, told) = saved(&arena, picture, own_set.then_some(&set));
            assert!(told.drawn.is_empty() && told.left.is_empty(), "{told:?}");

            assert_eq!([again.width, again.height], [first.width, first.height]);
            assert_eq!(again.mode, first.mode);
            assert_eq!(again.clear, first.clear);
            assert_eq!(again.palette, first.palette);
            assert_eq!(again.layers, first.layers);
            assert_eq!(again.tags, first.tags);
            assert_eq!(again.slices, first.slices);
            assert_eq!(again.grid, first.grid);
            let times = |ase: &Ase| ase.frames.iter().map(|f| f.ms).collect::<Vec<_>>();
            assert_eq!(times(&again), times(&first));
            for frame in 0..first.frames.len() {
                for layer in 0..first.layers.len() {
                    assert_eq!(
                        again.cel_over(layer, frame),
                        first.cel_over(layer, frame),
                        "layer {layer} in frame {frame} at {depth} bits"
                    );
                }
            }
            // The cel held over two frames is still one drawing.
            let held = |ase: &Ase, frame: usize| {
                let cels = &ase.frames[frame].cels;
                cels.iter()
                    .find(|cel| cel.layer == 2)
                    .map(|cel| cel.drawing)
            };
            assert_eq!(held(&again, 0), held(&again, 1));

            // And once more there and back.
            let (arena, picture, _, _) = opened(&again);
            let (third, _) = saved(&arena, picture, own_set.then_some(&set));
            assert_eq!(third, again);
        }
    }
}

#[test]
fn a_still_file_keeps_what_sue_does_not_show() {
    let mut first = read(&testkit::sprite(32)).unwrap();
    first.frames.drain(..2);
    first.frames.truncate(1);
    first.tags.truncate(1);
    first.tags[0].from = 0;
    first.tags[0].to = 0;
    let (arena, picture, _, _) = opened(&first);
    let (again, _) = saved(&arena, picture, None);
    assert_eq!(again.frames[0].ms, 50);
    assert_eq!(again.tags, first.tags);
    assert_eq!(again.layers, first.layers);
    for layer in 0..first.layers.len() {
        assert_eq!(again.cel_over(layer, 0), first.cel_over(layer, 0));
    }
    // The pixels above the canvas are in the file too.
    let body = again.frames[0].cels.iter().find(|cel| cel.layer == 2);
    assert_eq!(body.unwrap().at, [5, -1]);
}

#[test]
fn a_color_that_is_not_in_the_palette_makes_full_colors() {
    let first = read(&testkit::sprite(8)).unwrap();
    let (mut arena, picture, _, _) = opened(&first);
    let top = doc::add_raster_layer(
        &arena,
        picture,
        None,
        "New".to_owned(),
        Some([1, 2, 3, 255]),
    );
    top.unwrap().0.apply(&mut arena).unwrap();
    let (again, told) = saved(&arena, picture, None);
    assert_eq!(again.mode, Mode::Rgba);
    assert_eq!(told.left.len(), 1, "{told:?}");
    assert!(told.left[0].starts_with("colors that are not in the palette"));
    assert_eq!(again.palette.len(), first.palette.len());
}

#[test]
fn a_picture_with_a_color_set_of_its_own_is_saved_in_its_places() {
    let spec = doc::NewPicture {
        width: 4,
        height: 2,
        ..doc::NewPicture::default()
    };
    let (mut edit, picture) = doc::create(&spec).unwrap();
    let mut arena = Arena::new();
    edit.apply(&mut arena).unwrap();
    let red = Some([200, 30, 30, 255]);
    let layer = doc::add_raster_layer(&arena, picture, None, "Red".to_owned(), red);
    layer.unwrap().0.apply(&mut arena).unwrap();
    let paper = Some(([255, 255, 255], String::new()));
    let set = vec![paper, Some(([200, 30, 30], "Blood".to_owned()))];
    let (again, _) = saved(&arena, picture, Some(&set));
    assert_eq!(again.mode, Mode::Indexed);
    let red = again.palette.iter().find(|swatch| swatch.name == "Blood");
    assert_eq!(red.unwrap().rgba, [200, 30, 30, 255]);
    assert_eq!(again.palette[usize::from(again.clear)].rgba[3], 0);
    let top = again.layers.len() - 1;
    let pixels = again.cel_over(top, 0).unwrap();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [200, 30, 30, 255])
    );

    // Without one it has full colors, and what it uses as its palette.
    let (again, _) = saved(&arena, picture, None);
    assert_eq!(again.mode, Mode::Rgba);
    let colors = again.palette.iter().map(|swatch| swatch.rgba);
    assert!(colors.clone().any(|rgba| rgba == [200, 30, 30, 255]));
}

#[test]
fn masks_and_clipping_are_drawn_and_corrections_left_out() {
    let mut first = read(&testkit::sprite(32)).unwrap();
    first.layers[3].blend = BlendMode::Normal;
    first.layers[3].opacity = 255;
    let (mut arena, picture, _, _) = opened(&first);
    let hero = named_layer(&arena, picture, "Hero").id;
    SetProperty::new(hero, picture::BLEND, BlendMode::Normal.name())
        .apply(&mut arena)
        .unwrap();
    // A layer over all frames, clipped to the group below it.
    let blue = Some([20, 40, 220, 255]);
    let (mut spawn, id) =
        doc::add_raster_layer(&arena, picture, None, "Shade".to_owned(), blue).unwrap();
    spawn.apply(&mut arena).unwrap();
    SetProperty::new(id, picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(doc::folder_of(&arena, id), None);
    let before: Vec<_> = (0..10).map(|at| shown(&arena, picture, at)).collect();
    assert!(before[0].contains(&[20, 40, 220, 255]));
    assert!(
        before[0].contains(&[30, 30, 50, 255]),
        "only over the group"
    );
    let (again, told) = saved(&arena, picture, None);
    assert_eq!(told.drawn, ["clipping to the layer below"]);
    assert!(told.left.is_empty());
    let names: Vec<&str> = again
        .layers
        .iter()
        .map(|layer| layer.name.as_str())
        .collect();
    assert!(names.contains(&"Shade"), "{names:?}");

    // The file opened again looks as the picture did.
    let (other, page, _, _) = opened(&again);
    for (at, before) in (0..).zip(&before) {
        assert_eq!(&shown(&other, page, at), before, "frame {at}");
    }

    // A mask of the left half, over that.
    let (mut mask, _) = doc::new_mask(&arena, id, |x, _| if x < 2 { 1.0 } else { 0.0 }).unwrap();
    mask.apply(&mut arena).unwrap();
    let before = shown(&arena, picture, 0);
    let (again, told) = saved(&arena, picture, None);
    assert_eq!(told.drawn, ["masks", "clipping to the layer below"]);
    let (other, page, _, _) = opened(&again);
    assert_eq!(shown(&other, page, 0), before);

    // A Through folder is not there for clipping: it clips to the topmost
    // layer in it, which has nothing in the first frames.
    SetProperty::new(hero, picture::BLEND, BlendMode::Through.name())
        .apply(&mut arena)
        .unwrap();
    for at in [0, 4, 9] {
        let before = shown(&arena, picture, at);
        let (again, _) = saved(&arena, picture, None);
        let (other, page, _, _) = opened(&again);
        assert_eq!(shown(&other, page, at), before, "frame {at}");
    }

    let (mut edit, _) = doc::new_correction(&arena, picture, Some(hero), "Invert", "invert");
    edit.apply(&mut arena).unwrap();
    let (again, told) = saved(&arena, picture, None);
    assert_eq!(told.left, ["correction layers"]);
    assert!(again.layers.iter().all(|layer| layer.name != "Invert"));
}
