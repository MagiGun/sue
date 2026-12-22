use super::*;
use crate::anim::editing::{Selection, range};
use crate::anim::{self, motion};
use crate::composite::{self, Compositor, RenderOptions};
use sue_core::{Rate, ReversibleTransaction, SueFile};

const W: u32 = 256;
const H: u32 = 160;
const BASE: [f32; 2] = [44., 84.];
const TIP: [f32; 2] = [204., 84.];
const UP: [f32; 2] = [179., 36.];

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

fn document(animated: bool) -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: W,
        height: H,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture).last().unwrap().id;
    doc::rewrite(&arena, layer, "Sprig", |pixels, width, _| {
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (i as u32 % width) as f32 + 0.5;
            let y = (i as u32 / width) as f32 + 0.5;
            let d = |p: [f32; 2]| (x - p[0]).hypot(y - p[1]);
            let mut color = [0; 4];
            for (stem, side) in [(58., -1.), (82., 1.), (108., -1.), (137., 1.)] {
                let u: f32 = x - stem;
                let v = (y - 84.) * side;
                let long = (u + v - 30.) / 30.;
                let short = (v - u) / 14.;
                if long * long + short * short < 1. {
                    color = if side > 0. {
                        [25, 130, 121, 255]
                    } else {
                        [55, 187, 157, 255]
                    };
                    if (v - u).abs() < 1.5 {
                        color = [21, 72, 70, 255];
                    }
                }
            }
            if (44.0..=204.).contains(&x) && (y - 84.).abs() < 3. || d(BASE) < 9. {
                color = [19, 59, 72, 255];
            }
            for petal in 0..6 {
                let angle = petal as f32 * std::f32::consts::TAU / 6.;
                if d([TIP[0] + 15. * angle.cos(), TIP[1] + 15. * angle.sin()]) < 11. {
                    color = [224, 83, 74, 255];
                }
            }
            if d(TIP) < 10. {
                color = [255, 185, 48, 255];
            }
            pixel.copy_from_slice(&color);
        }
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    if animated {
        setup::create_timeline(&arena, picture, 12, 25, &setup::Settings::named("Bend"))
            .apply(&mut arena)
            .unwrap();
    }
    (arena, picture, layer)
}

fn pose(arena: &Arena, picture: EntityId, layer: EntityId) -> Rig {
    let mut rig = Rig::open(arena, picture, layer).unwrap();
    rig.add(BASE).unwrap();
    rig.add([111., 84.]).unwrap();
    let tip = rig.add(TIP).unwrap();
    assert!(rig.key(tip, at(12), UP, Ease::Smooth));
    rig
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut writer = sue_core::codec::Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

fn round_trip(arena: &Arena) -> Arena {
    let mut file = SueFile::new();
    file.set_arena(arena);
    SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap()
}

fn apply(arena: &mut Arena, mut edit: Edit) {
    let before = bytes(arena);
    edit.apply(arena).unwrap();
    let after = bytes(arena);
    assert!(before != after);
    edit.revert(arena).unwrap();
    assert!(bytes(arena) == before);
    edit.apply(arena).unwrap();
    assert!(bytes(arena) == after);
}

fn render(arena: &Arena, picture: EntityId, frame: u32) -> Vec<u8> {
    let view = anim::frame_view(arena, picture, frame, None, None).unwrap();
    composite::render_view(
        arena,
        picture,
        [0, 0, W, H],
        RenderOptions::default(),
        Some(&view),
    )
}

fn pixel(image: &[u8], x: u32, y: u32) -> &[u8] {
    let start = ((y * W + x) * 4) as usize;
    &image[start..start + 4]
}

#[test]
fn pin_draft_is_non_destructive_and_canvas_preview_export_and_reopen_agree() {
    let (mut arena, picture, layer) = document(true);
    let source = doc::raster(&arena, layer)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let original = bytes(&arena);
    let still = render(&arena, picture, 0);
    let rig = pose(&arena, picture, layer);
    let mut draft = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    rig.preview(&mut draft, at(12), false);
    let (preview, size) = composite::preview_frame(&arena, picture, [W, H], &draft, None).unwrap();
    assert_eq!(size, [W, H]);
    assert_eq!(pixel(&preview, 179, 36), [255, 185, 48, 255]);
    assert_eq!(pixel(&preview, 44, 84), pixel(&still, 44, 84));
    assert_ne!(pixel(&preview, 204, 84), pixel(&still, 204, 84));
    assert!(bytes(&arena) == original);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(doc::raster(&arena, layer).unwrap().bytes().unwrap() == source);
    let loaded = round_trip(&arena);
    let mut board = anim::storyboard::Board::open(&loaded, picture).unwrap();
    board.add(board.active(), 12, 12, "Tip".to_owned()).unwrap();
    let (reel, _) = board.frame(0, 0).unwrap().render(&loaded, [W, H]).unwrap();
    assert!(reel == preview);
    let mut screen = Compositor::new(picture);
    for frame in [0, 3, 6, 12, 6, 0, 12] {
        let view = anim::frame_view(&loaded, picture, frame, None, None).unwrap();
        assert_eq!(view.pins.is_empty(), frame == 0);
        let rendered = render(&loaded, picture, frame);
        if frame == 0 {
            assert!(rendered == still);
        }
        if frame == 12 {
            assert!(rendered == preview);
            let point = view.sample_map(&loaded, layer).unwrap().at(UP);
            assert!((point[0] - TIP[0]).hypot(point[1] - TIP[1]) < 1.);
        }
        let flat = composite::flatten_view(&loaded, picture, RenderOptions::default(), Some(&view))
            .unwrap();
        assert!(flat.bytes().unwrap() == rendered);
        let (crop, _) =
            composite::preview_frame(&loaded, picture, [33, 18], &view, Some([167, 26, 33, 18]))
                .unwrap();
        for row in 0..18 {
            let offset = ((row + 26) * W as usize + 167) * 4;
            assert_eq!(
                &crop[row * 132..row * 132 + 132],
                &rendered[offset..offset + 132]
            );
        }
        screen.set_view(Some(view));
        screen.sync(&loaded);
        assert!(
            screen.display().0 == rendered,
            "stale display on frame {frame}"
        );
    }
    let saved = Rig::open(&loaded, picture, layer).unwrap();
    assert!(saved.edit(&loaded).unwrap().is_none());
    assert_eq!(saved.pin(2, at(12)).unwrap().to, UP);
    assert_eq!(saved.times(2), [at(0), at(12)]);
}

#[test]
fn retiming_a_pin_replaces_only_that_controls_key_in_one_undo() {
    let (mut arena, picture, layer) = document(true);
    let mut rig = pose(&arena, picture, layer);
    rig.key(0, at(12), [50., 95.], Ease::Hold);
    rig.key(2, at(17), [175., 44.], Ease::Linear);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let mut draft = Rig::open(&arena, picture, layer).unwrap();
    assert!(draft.move_key(2, at(12), at(17)));
    assert_eq!(draft.times(2), [at(0), at(17)]);
    assert_eq!(draft.times(0), [at(0), at(12)]);
    assert_eq!(draft.pin(2, at(17)).unwrap().to, UP);
    assert_eq!(draft.ease(2, at(17)), Some(Ease::Smooth));
    let edit = draft.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let stored = Rig::open(&arena, picture, layer).unwrap();
    assert_eq!(stored.pin(2, at(17)), draft.pin(2, at(17)));
    assert_eq!(stored.pin(0, at(12)), rig.pin(0, at(12)));
}

#[test]
fn masks_and_source_pixels_follow_the_same_inverse_pin_map() {
    let (mut arena, picture, layer) = document(true);
    let (mut mask, _) = doc::new_mask(&arena, layer, |x, y| {
        if (x as f32 - TIP[0]).hypot(y as f32 - TIP[1]) < 8. {
            1.
        } else {
            0.
        }
    })
    .unwrap();
    mask.apply(&mut arena).unwrap();
    let edit = pose(&arena, picture, layer).edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let frame = render(&arena, picture, 12);
    assert_eq!(pixel(&frame, 179, 36), [255, 185, 48, 255]);
    assert_eq!(pixel(&frame, 44, 84), [255; 4]);
}

#[test]
fn a_resting_binding_and_removing_the_last_pin_leave_painting_available() {
    let (mut arena, picture, layer) = document(true);
    let mut rig = Rig::open(&arena, picture, layer).unwrap();
    rig.add(TIP).unwrap();
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(!motion::keyframes_on(arena.get_by_id(layer).unwrap()));
    let mut rig = Rig::open(&arena, picture, layer).unwrap();
    assert!(rig.key(0, at(6), UP, Ease::Smooth));
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(motion::keyframes_on(arena.get_by_id(layer).unwrap()));
    let mut rig = Rig::open(&arena, picture, layer).unwrap();
    assert!(rig.remove(0));
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(!motion::keyframes_on(arena.get_by_id(layer).unwrap()));
}

#[test]
fn first_edit_on_a_still_creates_the_timeline_and_removing_pins_leaves_other_channels() {
    let (mut arena, picture, layer) = document(false);
    assert!(timeline(&arena, picture).is_none());
    let mut rig = Rig::open(&arena, picture, layer).unwrap();
    assert!(rig.edit(&arena).unwrap().is_none());
    let i = rig.add(TIP).unwrap();
    rig.key(i, at(6), [214., 84.], Ease::Linear);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert_eq!(
        timeline(&arena, picture).unwrap().rate,
        Rate::new(START_FPS, 1)
    );
    assert_eq!(anim::length(&arena, picture), START_LENGTH);
    SetProperty::new(layer, picture::X, 3_i64)
        .apply(&mut arena)
        .unwrap();
    motion::key(
        &arena,
        layer,
        at(0),
        &[(motion::POSITION_X, 4.)],
        Ease::Smooth,
    )
    .apply(&mut arena)
    .unwrap();
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    assert_eq!(
        view.sample_map(&arena, layer).unwrap().at([221., 84.]),
        [207., 84.]
    );
    assert_eq!(
        pixel(&render(&arena, picture, 12), 221, 84),
        [255, 185, 48, 255]
    );
    let mut rig = Rig::open(&arena, picture, layer).unwrap();
    assert!(rig.remove(0));
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let entity = arena.get_by_id(layer).unwrap();
    assert!(entity.property(PROPERTY).is_none());
    assert_eq!(entity.ext::<Animation>().unwrap().channels().count(), 1);
    assert_eq!(
        pixel(&render(&arena, picture, 12), 211, 84),
        [255, 185, 48, 255]
    );
}

#[test]
fn smooth_hold_linear_repeat_and_disabled_keyframes_share_the_layer_clock() {
    let (mut arena, picture, layer) = document(true);
    let mut rig = pose(&arena, picture, layer);
    let y = |rig: &Rig| rig.pin(2, at(3)).unwrap().to[1];
    assert!((y(&rig) - 76.5).abs() < 0.01);
    assert!(rig.set_ease(2, at(0), Ease::Hold));
    assert_eq!(y(&rig), TIP[1]);
    assert!(rig.set_ease(2, at(0), Ease::Linear));
    assert!((y(&rig) - 72.).abs() < 0.01);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let track = setup::track_of_layer(timeline(&arena, picture).unwrap(), layer).unwrap();
    let selection = Selection::dragged(vec![track], 0, 12);
    let cycle = range::Cycle {
        copies: 1,
        ping_pong: true,
    };
    let edit = range::change(&arena, picture, &selection, range::Operation::Repeat(cycle))
        .unwrap()
        .unwrap();
    apply(&mut arena, edit);
    let rig = Rig::open(&arena, picture, layer).unwrap();
    assert_eq!(rig.pin(2, at(15)), rig.pin(2, at(9)));
    let keys = motion::copy_keys(&arena, layer, Rate::new(12, 1), 0, 13);
    let (other, _, other_layer) = document(true);
    assert!(motion::paste_keys(&other, other_layer, Rate::new(12, 1), 0, &keys).is_none());
    motion::enable_keyframes(layer, false)
        .apply(&mut arena)
        .unwrap();
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    assert!(view.pins.is_empty());
    assert!(Rig::open(&arena, picture, layer).is_err());
    motion::enable_keyframes(layer, true)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        pixel(&render(&arena, picture, 12), 179, 36),
        [255, 185, 48, 255]
    );
}

#[test]
fn locked_stale_malformed_and_excess_pins_are_rejected_without_pixel_changes() {
    let (mut arena, picture, layer) = document(true);
    let mut rig = pose(&arena, picture, layer);
    assert!(rig.add(BASE).is_none());
    assert!(rig.add([f32::NAN, 0.]).is_none());
    assert!(!rig.bind(0, [-1., 1.]));
    assert!(!rig.key(0, at(0), [f32::INFINITY, 1.], Ease::Smooth));
    assert!(rig.delete_key(2, at(12)));
    assert_eq!(rig.pin(2, at(12)).unwrap().to, TIP);
    for i in rig.len()..LIMIT {
        rig.add([i as f32, 10.]).unwrap();
    }
    assert!(rig.add([20., 20.]).is_none());
    SetProperty::new(layer, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(rig.edit(&arena).is_err());
    assert!(Rig::open(&arena, picture, layer).is_err());
    SetProperty::new(layer, picture::LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    assert!(rig.edit(&arena).is_err());
    let before = render(&arena, picture, 0);
    SetProperty::new(layer, PROPERTY, Value::List(vec![Value::Int(VERSION + 1)]))
        .apply(&mut arena)
        .unwrap();
    motion::key(
        &arena,
        layer,
        at(0),
        &[(motion::POSITION_X, 0.)],
        Ease::Hold,
    )
    .apply(&mut arena)
    .unwrap();
    let bytes_before = bytes(&arena);
    assert!(Rig::open(&arena, picture, layer).is_err());
    assert!(render(&arena, picture, 0) == before);
    assert!(bytes(&arena) == bytes_before);
}

/// Write four frames of a reopened rig. The caller supplies a new file.
#[test]
#[ignore = "set SUE_PINS_PREVIEW to a new PNG file"]
fn animated_pins_review_sheet() {
    use std::io::Write;
    let (mut arena, picture, layer) = document(true);
    let mut rig = pose(&arena, picture, layer);
    rig.key(2, at(24), [185., 122.], Ease::Smooth);
    rig.edit(&arena)
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let arena = round_trip(&arena);
    if let Some(path) = std::env::var_os("SUE_PIN_EXAMPLE") {
        let mut project = SueFile::new();
        project.set_arena(&arena);
        std::fs::File::create_new(path)
            .unwrap()
            .write_all(&project.to_bytes())
            .unwrap();
    }
    let width = W * 4 + 5 * 6;
    let height = H + 12;
    let mut sheet = vec![215; (width * height * 4) as usize];
    for p in sheet.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    for (col, frame) in [0, 6, 12, 24].into_iter().enumerate() {
        let image = render(&arena, picture, frame);
        for (row, pixels) in image.as_chunks::<{ W as usize * 4 }>().0.iter().enumerate() {
            let i = ((row + 6) * width as usize + 6 + col * (W as usize + 6)) * 4;
            sheet[i..i + pixels.len()].copy_from_slice(pixels);
        }
    }
    let png = sue_io::encode_png_rgba(width, height, &sheet).unwrap();
    let path = std::env::var_os("SUE_PINS_PREVIEW").expect("new PNG path");
    std::fs::File::create_new(path)
        .unwrap()
        .write_all(&png)
        .unwrap();
}
