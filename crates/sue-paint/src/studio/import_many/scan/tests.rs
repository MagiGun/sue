//! Synthetic sheets make the peg centres and every expected pixel known.

use super::*;
use crate::{anim, doc};
use sue_core::{Arena, PixelFormat, RasterTile2D, ReversibleTransaction, UndoStack};

const PAGE: [u32; 2] = [240, 160];

fn paper([w, h]: [u32; 2]) -> RasterTile2D {
    RasterTile2D::from_bytes(
        w,
        h,
        PixelFormat::Rgba8,
        vec![255; w as usize * h as usize * 4],
    )
    .unwrap()
}

fn put(tile: &mut RasterTile2D, [x, y]: [u32; 2], colour: [u8; 4]) {
    let i = ((y * tile.width() + x) * 4) as usize;
    tile.bytes_mut().unwrap()[i..i + 4].copy_from_slice(&colour);
}

fn pixel(tile: &RasterTile2D, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * tile.width() + x) * 4) as usize;
    tile.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

fn punch(tile: &mut RasterTile2D, side: Margin, x: i32, y: i32, slot: bool) {
    let bytes = tile.bytes_mut().unwrap();
    for v in (y - 5)..=(y + 5) {
        for u in (x - 8)..=(x + 8) {
            let ink = if slot {
                (v - y).abs() <= 2
            } else {
                (u - x).pow(2) + (v - y).pow(2) <= 25
            };
            if !ink || !(0..240).contains(&u) || !(0..160).contains(&v) {
                continue;
            }
            let index = match side {
                Margin::Top => v * 240 + u,
                Margin::Bottom => (159 - v) * 240 + u,
                Margin::Left => u * 160 + v,
                Margin::Right => u * 160 + 159 - v,
            };
            let i = index as usize * 4;
            bytes[i..i + 4].copy_from_slice(&[8, 8, 8, 255]);
        }
    }
}

fn sheet(side: Margin, dx: i32, dy: i32, tilt: i32) -> RasterTile2D {
    let mut tile = paper(if matches!(side, Margin::Top | Margin::Bottom) {
        PAGE
    } else {
        [160, 240]
    });
    for k in [-1, 0, 1] {
        punch(
            &mut tile,
            side,
            120 + dx + k * 75,
            13 + dy + k * tilt,
            k != 0,
        );
    }
    tile
}

fn options() -> Options {
    Options {
        margin: Margin::Top,
        ..Options::default()
    }
}

fn review(tiles: &[RasterTile2D], canvas: [u32; 2], options: Options) -> Review {
    let paths: Vec<_> = (0..tiles.len())
        .map(|i| PathBuf::from(i.to_string()))
        .collect();
    prepare::prepare(
        &paths,
        canvas,
        options,
        |path| {
            let index: usize = path.to_str().unwrap().parse().unwrap();
            Ok((format!("cel{}", index + 1), tiles[index].clone()))
        },
        |_| true,
    )
    .unwrap()
}

#[test]
fn review_charges_retained_canvases_once_and_never_skips_over_budget() {
    // Two 2 x 2 canvases fit exactly. The repeated scans are freshly
    // decoded, so fitting them also checks sharing after preparation.
    let paths = ["a", "a", "bad", "b", "b", "c", "d"].map(PathBuf::from);
    let run = |count: usize| {
        prepare::prepare_with_limit(
            &paths[..count],
            [2, 2],
            Options {
                register: false,
                ..options()
            },
            32,
            |path| {
                let name = path.to_str().unwrap();
                if name == "bad" {
                    return Err("unreadable".into());
                }
                assert_ne!(name, "d", "stop as soon as the review is too large");
                let mut tile = paper([2, 2]);
                put(&mut tile, [1, 1], [name.as_bytes()[0], 0, 0, 255]);
                Ok((name.into(), tile))
            },
            |_| true,
        )
    };
    let take = run(5).unwrap();
    assert_eq!(take.rejected, 1);
    assert_eq!(take.pictures().count(), 4);
    assert!(take.approved(true));
    let first = &take.frames[0].as_ref().unwrap().tile;
    let repeated = &take.frames[1].as_ref().unwrap().tile;
    assert!(std::ptr::eq(
        first.bytes().unwrap(),
        repeated.bytes().unwrap()
    ));
    assert!(run(7).is_err());
}

#[test]
fn registration_charges_the_fitted_canvas_instead_of_the_decoded_page() {
    let paths = ["a", "b"].map(PathBuf::from);
    let review = prepare::prepare_with_limit(
        &paths,
        [260, 180],
        options(),
        2 * u64::from(PAGE[0]) * u64::from(PAGE[1]) * 4,
        |path| {
            let mut tile = sheet(Margin::Top, 0, 0, 0);
            if path == paths[1].as_path() {
                put(&mut tile, [70, 70], [255, 0, 0, 255]);
            }
            Ok(("scan".into(), tile))
        },
        |_| true,
    );
    assert!(review.is_err());
}

#[test]
fn oversized_and_overflowing_review_canvases_fail_before_registration() {
    for canvas in [[20_000, 20_000], [u32::MAX, u32::MAX]] {
        let result = prepare::prepare(
            &[PathBuf::from("scan")],
            canvas,
            options(),
            |_| panic!("an impossible canvas should fail before reading the first scan"),
            |_| true,
        );
        assert!(result.is_err());
    }
}

#[test]
fn peg_strips_work_on_each_edge_and_detect_a_two_hole_pair() {
    for side in [Margin::Top, Margin::Bottom, Margin::Left, Margin::Right] {
        let tile = sheet(side, 0, 0, 0);
        let found = pegs::detect(&tile, side, 20).unwrap();
        assert_eq!(found.holes.len(), 3);
        let expected = match side {
            Margin::Top => [120.5, 13.5],
            Margin::Bottom => [120.5, 146.5],
            Margin::Left => [13.5, 120.5],
            Margin::Right => [146.5, 120.5],
        };
        assert_eq!(found.holes[1].at, expected);
    }
    let mut pair = paper(PAGE);
    punch(&mut pair, Margin::Bottom, 60, 15, false);
    punch(&mut pair, Margin::Bottom, 180, 15, false);
    let marks = pegs::detect(&pair, Margin::Bottom, 20).unwrap();
    assert_eq!(marks.holes.len(), 2);
    assert!(pegs::detect(&pair, Margin::Top, 20).is_err());
    assert!(pegs::detect(&pair, Margin::Bottom, 8).is_err());
}

#[test]
fn registration_keeps_both_opposite_page_edges_and_exact_integer_ink() {
    let red = [211, 5, 33, 255];
    let mut first = sheet(Margin::Top, 0, 0, 0);
    let mut next = sheet(Margin::Top, 6, 4, 0);
    put(&mut first, [70, 70], red);
    put(&mut next, [76, 74], red);
    let take = review(&[first, next], [260, 180], options());
    assert_eq!(take.rejected, 0);
    let a = &take.frames[0].as_ref().unwrap().tile;
    let b = &take.frames[1].as_ref().unwrap().tile;
    assert_eq!(pixel(a, 83, 82), red);
    assert_eq!(pixel(b, 83, 82), red);
    assert_eq!(pixel(a, 252, 171), [255; 4]);
    assert_eq!(pixel(b, 7, 8), [255; 4]);
    assert_eq!(pixel(b, 6, 8), [0; 4]);
    assert_eq!(pixel(a, 253, 171), [0; 4]);
    assert_eq!(
        take.frames[1].as_ref().unwrap().pose.unwrap().shift,
        [-6.0, -4.0]
    );
}

#[test]
fn registration_derotates_about_the_pegs_and_fits_the_full_take() {
    let first = sheet(Margin::Top, 0, 0, 0);
    let next = sheet(Margin::Top, 3, 1, 4);
    let from = pegs::detect(&next, Margin::Top, 20).unwrap();
    let to = pegs::detect(&first, Margin::Top, 20).unwrap();
    let pose = from.align(&to, PAGE).unwrap();
    assert!((pose.angle.to_degrees() + 3.053).abs() < 0.01);
    assert!(pose.confidence > 0.8);
    for (source, target) in from.holes.iter().zip(&to.holes) {
        let [x, y] = pose.map(source.at);
        assert!((x - target.at[0]).hypot(y - target.at[1]) < 0.15);
    }
    let take = review(&[first, next], PAGE, options());
    let fit = take.fit.unwrap();
    assert!(fit.scale < 1.0 && fit.scale > 0.8);
    for item in take.frames {
        let frame = item.unwrap();
        let [x, y] = fit.centres[1];
        assert!(pixel(&frame.tile, x.floor() as u32, y.floor() as u32)[0] < 32);
    }
}

#[test]
fn registration_refuses_an_ambiguous_reference_and_inconsistent_spacing() {
    let mut four = paper(PAGE);
    for x in [30, 90, 150, 210] {
        punch(&mut four, Margin::Top, x, 14, false);
    }
    assert!(pegs::detect(&four, Margin::Top, 20).is_err());
    let mut clipped = sheet(Margin::Top, 0, -12, 0);
    assert!(pegs::detect(&clipped, Margin::Top, 20).is_err());
    clipped.bytes_mut().unwrap().fill(0);
    assert!(
        pegs::detect(&clipped, Margin::Top, 20).is_err(),
        "transparent RGB is not a mark"
    );
    let mut wrong = paper(PAGE);
    for x in [55, 120, 185] {
        punch(&mut wrong, Margin::Top, x, 14, x != 120);
    }
    let take = review(
        &[sheet(Margin::Top, 0, 0, 0), wrong, clipped],
        PAGE,
        options(),
    );
    assert_eq!(take.rejected, 2);
    assert!(!take.approved(false));
    assert!(take.approved(true));
    assert_eq!(take.pictures().count(), 1);
    let mut reads = 0;
    let result = prepare::prepare(
        &["a".into(), "b".into()],
        PAGE,
        options(),
        |_| {
            reads += 1;
            Ok(("ambiguous".into(), four.clone()))
        },
        |_| true,
    );
    assert!(result.is_err());
    assert_eq!(
        reads, 1,
        "never substitute another drawing for the reference"
    );
}

#[test]
fn cleanup_preserves_pencil_coverage_and_does_not_join_or_thin_lines() {
    let size = [9, 8];
    let mut tile = paper(size);
    for (i, rgba) in [
        [0, 0, 0, 128],
        [120, 120, 120, 255],
        [239, 239, 239, 255],
        [240, 240, 240, 255],
    ]
    .into_iter()
    .enumerate()
    {
        put(&mut tile, [i as u32 + 1, i as u32 + 1], rgba);
    }
    put(&mut tile, [7, 4], [0, 0, 0, 255]);
    let result = review(
        &[tile],
        size,
        Options {
            register: false,
            dust: true,
            ink: true,
            paper: 240.,
            ..options()
        },
    );
    let frame = result.frames[0].as_ref().unwrap();
    assert_eq!(frame.dust, 1);
    for (i, alpha) in [128, 128, 1, 0].into_iter().enumerate() {
        assert_eq!(
            pixel(&frame.tile, i as u32 + 1, i as u32 + 1),
            [0, 0, 0, alpha]
        );
    }
    assert_eq!(pixel(&frame.tile, 7, 4), [0; 4]);
    assert!(frame.pose.is_none());
}

#[test]
fn dust_alone_preserves_colour_and_pegs_are_cleared_only_on_request() {
    let mut first = sheet(Margin::Top, 0, 0, 0);
    let colour = [17, 21, 179, 223];
    for x in 30..38 {
        put(&mut first, [x, 70], colour);
    }
    put(&mut first, [20, 68], [0, 0, 0, 255]);
    let plain = review(
        std::slice::from_ref(&first),
        PAGE,
        Options {
            dust: true,
            ..options()
        },
    );
    let out = &plain.frames[0].as_ref().unwrap().tile;
    assert_eq!(pixel(out, 20, 68), [255; 4]);
    assert_eq!(pixel(out, 33, 70), colour);
    assert_eq!(pixel(out, 120, 13), [8, 8, 8, 255]);
    put(&mut first, [115, 8], [0, 0, 0, 255]);
    let cleaned = review(
        std::slice::from_ref(&first),
        PAGE,
        Options {
            clear_pegs: true,
            ink: true,
            ..options()
        },
    );
    let tile = &cleaned.frames[0].as_ref().unwrap().tile;
    assert_eq!(pixel(tile, 120, 13), [0; 4]);
    assert_eq!(pixel(tile, 45, 13), [0; 4]);
    assert_eq!(
        pixel(tile, 115, 8),
        [0, 0, 0, 255],
        "pencil dot beside the hole"
    );
    assert_eq!(pixel(&first, 20, 68), [0, 0, 0, 255], "original unchanged");
}

#[test]
fn changed_files_and_cancellation_do_not_enter_the_ready_set() {
    let paths = ["1".into(), "2".into()];
    let mut reads = 0;
    let take = prepare::prepare(
        &paths,
        PAGE,
        options(),
        |_| {
            reads += 1;
            Ok((
                "s".into(),
                sheet(Margin::Top, if reads == 4 { 2 } else { 0 }, 0, 0),
            ))
        },
        |_| true,
    )
    .unwrap();
    assert_eq!(take.rejected, 1);
    assert!(take.frames[1].is_err());
    let mut reads = 0;
    let interrupted = prepare::prepare(
        &paths,
        PAGE,
        options(),
        |_| {
            reads += 1;
            Ok(("s".into(), sheet(Margin::Top, 0, 0, 0)))
        },
        |progress| progress == 0.0,
    );
    assert!(interrupted.is_err());
    assert_eq!(reads, 1);
}

#[test]
fn reviewed_scans_import_in_one_step_with_holds_and_explicit_failure_consent() {
    let frame = sheet(Margin::Top, 0, 0, 0);
    let mut later = frame.clone();
    put(&mut later, [52, 42], [2, 2, 2, 255]);
    let take = review(
        &[frame.clone(), frame, paper(PAGE), later],
        PAGE,
        Options {
            ink: true,
            clear_pegs: true,
            ..options()
        },
    );
    let mut scan = Scan::new(PAGE);
    assert!(
        scan.checked(4, Some(PAGE)).unwrap().is_none(),
        "opt in only"
    );
    scan.session = Some(Box::new(Session {
        ready: Some(Ready {
            result: Arc::new(take),
            index: 0,
            skip: false,
            preview: None,
        }),
        ..Session::default()
    }));
    assert!(scan.checked(4, Some(PAGE)).is_err());
    scan.session.as_mut().unwrap().ready.as_mut().unwrap().skip = true;
    assert!(scan.checked(5, Some(PAGE)).is_err());
    assert!(scan.checked(4, Some([241, 160])).is_err());
    let approved = scan.checked(4, Some(PAGE)).unwrap().unwrap();
    let mut arena = Arena::new();
    let (mut edit, picture) = doc::create(&doc::NewPicture {
        width: PAGE[0],
        height: PAGE[1],
        paper: None,
        ..Default::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let timing = anim::SequenceTiming {
        new_fps: 24.,
        hold_identical: true,
        retained_bytes: None,
    };
    let (edit, row) = anim::import_sequence(
        &arena,
        picture,
        None,
        "Scans",
        approved.pictures(),
        timing,
        "Import",
    )
    .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(seq.rate.as_f64(), 24.0);
    assert_eq!(anim::length(&arena, picture), 3);
    let clips = seq.tracks[row].clips();
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[0].duration.frame(seq.rate), 2);
    let source = clips[1].source;
    assert_eq!(arena.get_by_id(source).unwrap().name(), "cel4");
    let last = doc::raster(&arena, source).unwrap();
    assert_eq!(pixel(last, 120, 13), [0; 4]);
    assert_eq!(pixel(last, 52, 42), [0, 0, 0, 253]);
    history.undo(&mut arena).unwrap();
    assert!(anim::timeline(&arena, picture).is_none());
    history.redo(&mut arena).unwrap();
    assert_eq!(
        pixel(doc::raster(&arena, source).unwrap(), 52, 42),
        [0, 0, 0, 253]
    );
    scan.invalidate();
    assert!(scan.checked(4, Some(PAGE)).is_err());
}
