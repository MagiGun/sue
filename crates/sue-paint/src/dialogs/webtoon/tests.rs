use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, UndoStack};
use sue_model::picture;

use super::{Layout, Review, layout::OPTIONS};
use crate::{composite, doc, lettering};

fn picture_of([width, height]: [u32; 2]) -> (Arena, EntityId, UndoStack<Arena>) {
    let mut arena = Arena::new();
    let mut history = UndoStack::new();
    let (edit, picture) = doc::create(&doc::NewPicture {
        width,
        height,
        ..doc::NewPicture::default()
    })
    .unwrap();
    history.apply(&mut arena, edit).unwrap();
    (arena, picture, history)
}

#[test]
fn layout_keeps_partial_files_and_scales_past_four_gib_without_allocating() {
    let huge = Layout::new([200, 20_000], 1280, 4000).unwrap();
    assert_eq!(huge.size, [4000, 400_000]);
    assert_eq!(huge.pieces(), 313);
    assert_eq!(huge.rows(312), Some(399_360..400_000));
    assert_eq!(huge.rows(313), None);
    assert_eq!(huge.rows(u32::MAX), None);
    let exact = Layout::new([100, 400], 200, 100).unwrap();
    assert_eq!(exact.pieces(), 2);
    assert_eq!(exact.rows(1), Some(200..400));
    assert_eq!(Layout::new([20_000, 1], 200, 100).unwrap().size, [100, 1]);
    assert!(Layout::new([0, 500], 200, 100).is_none());
    assert!(Layout::new([1, u32::MAX], 200, 4000).is_none());
    assert!(Layout::new([100, 500], 0, 100).is_none());
    assert!(Layout::new([100, 500], 200, 4001).is_none());
}

#[test]
fn resizing_bands_is_identical_to_resizing_a_whole_strip_with_alpha() {
    let from = [17, 35];
    let stride = from[0] as usize * 4;
    let pixels: Vec<u8> = (0..stride * from[1] as usize)
        .map(|i| (i * 37 / 3) as u8)
        .collect();
    for to in [[7, 13], [31, 71], [23, 14], [1, 1], from] {
        let expected = if from == to {
            pixels.clone()
        } else {
            doc::resize_rgba(&pixels, from, to)
        };
        for rows in [1, 2, 5, 13] {
            let mut output = vec![0; expected.len()];
            for (index, band) in output.chunks_mut(rows * to[0] as usize * 4).enumerate() {
                assert!(doc::resize_rgba_rows(
                    from,
                    to,
                    (index * rows) as u32,
                    band,
                    |part| {
                        pixels[part.start as usize * stride..part.end as usize * stride].to_vec()
                    }
                ));
            }
            assert_eq!(output, expected);
        }
    }
    assert!(!doc::resize_rgba_rows(
        from,
        [1, 1],
        1,
        &mut [0_u8; 4],
        |_| unreachable!()
    ));
    assert!(!doc::resize_rgba_rows(
        from,
        [1, 1],
        0,
        &mut [0_u8; 3],
        |_| unreachable!()
    ));
    assert!(!doc::resize_rgba_rows(
        from,
        [1, 1],
        0,
        &mut [0_u8; 4],
        |_| { Vec::new() }
    ));
}

#[test]
fn rendered_pieces_match_a_single_export_and_the_reader_omits_drafts() {
    let size = [101, 401];
    let (mut arena, picture, mut history) = picture_of(size);
    let pixels = (0..size[1])
        .flat_map(|y| (0..size[0]).flat_map(move |x| [x as u8, y as u8, 30, 255]))
        .collect();
    let raster = RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).unwrap();
    let (spawn, layer) =
        doc::add_layer_pixels(&arena, picture, None, "Lines".to_owned(), raster).unwrap();
    history.apply(&mut arena, spawn).unwrap();
    let flat = composite::render(&arena, picture, [0, 0, size[0], size[1]], OPTIONS);
    for width in [100, 101, 137] {
        let layout = Layout::new(size, 200, width).unwrap();
        let mut joined = Vec::new();
        for i in 0..layout.pieces() {
            let tile = layout.render_piece(&arena, picture, i, || Ok(())).unwrap();
            joined.extend_from_slice(tile.bytes().unwrap());
        }
        assert_eq!(joined, doc::resize_rgba(&flat, size, layout.size));
        assert!(
            layout
                .render_piece(&arena, picture, 0, || Err("Stop".to_owned()))
                .is_err()
        );
    }
    let preview =
        |arena: &Arena| composite::preview_rows(arena, picture, 117..118, [1, 1], OPTIONS);
    assert_eq!(preview(&arena).unwrap(), [50, 117, 30, 255]);
    history
        .apply(&mut arena, doc::set(layer, picture::DRAFT, true))
        .unwrap();
    assert_eq!(preview(&arena).unwrap(), [255; 4]);
    assert!(composite::preview_rows(&arena, picture, 400..402, [1, 1], OPTIONS).is_none());
}

#[test]
fn only_cuts_inside_the_printed_text_are_reported_in_order() {
    let size = [200, 1200];
    let layout = Layout::new(size, 200, 100).unwrap();
    let mut review = Review::default();
    review.insert("Edge".into(), [0.0, 400.0, 100.0, 800.0], [0, 0], size);
    assert_eq!(review.next_cut(layout, 0), None);
    assert!(!review.has_warnings());
    review.insert("Late".into(), [0.0, 790.0, 90.0, 810.0], [0, 0], size);
    review.insert("Early".into(), [0.0, 10.0, 90.0, 40.0], [0, 380], size);
    review.insert("Outside".into(), [0.0, 10.0, 90.0, 900.0], [-110, 0], size);
    assert!(review.has_warnings());
    assert_eq!(review.next_cut(layout, 0), Some((1, "Early")));
    assert_eq!(review.next_cut(layout, 1), Some((2, "Late")));
    assert_eq!(review.next_cut(layout, 2), Some((1, "Early")));
}

#[test]
fn hidden_and_draft_lettering_do_not_trigger_cut_warnings() {
    let size = [200, 400];
    let (mut arena, picture, mut history) = picture_of(size);
    let mut line = lettering::Lettering::new([20.0, 165.0], [20, 20, 20]);
    line.content = "Ink\nInk".to_owned();
    let entity = lettering::text_layer(&line, size[0], size[1]).unwrap();
    let id = entity.id();
    let spawn = doc::landed(&arena, picture, None, entity);
    history.apply(&mut arena, spawn).unwrap();
    let layout = Layout::new(size, 200, 200).unwrap();
    let crosses = |arena: &Arena| {
        Review::read(arena, picture, size)
            .next_cut(layout, 0)
            .is_some()
    };
    assert!(crosses(&arena));
    history
        .apply(&mut arena, doc::set(id, picture::VISIBLE, false))
        .unwrap();
    assert!(!crosses(&arena));
    history
        .apply(&mut arena, doc::set(id, picture::VISIBLE, true))
        .unwrap();
    assert!(crosses(&arena));
    history
        .apply(&mut arena, doc::set(id, picture::DRAFT, true))
        .unwrap();
    assert!(!crosses(&arena));
}
