use super::*;
use crate::anim::motion;
use crate::composite::{self, Compositor, FrameView, RenderOptions};
use sue_core::{Color, Rate, ReversibleTransaction, SueFile, UndoStack, txn::SetExtension};

const FULL: [u32; 4] = [0, 0, 24, 16];
const CLEAR: RenderOptions = RenderOptions {
    paper: false,
    drafts: false,
};

fn time(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

/// A held cel, another drawing, a reuse, and an intentional blank.
fn scene() -> (Arena, EntityId, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: FULL[2],
        height: FULL[3],
        paper: Some(Color::srgb8(255, 255, 255)),
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, picture, 12, 12)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
    let mut add = |frame: u32, x: usize| {
        let (mut edit, id) = anim::new_cel(&arena, picture, folder, frame).unwrap();
        edit.apply(&mut arena).unwrap();
        let pixels = doc::raster_mut(&mut arena, id)
            .unwrap()
            .bytes_mut()
            .unwrap();
        for y in 4..8 {
            pixels.as_chunks_mut::<4>().0[y * 24 + x..y * 24 + x + 4].fill([240, 90, 20, 255]);
        }
        id
    };
    let first = add(0, 2);
    add(4, 11);
    let before = anim::timeline(&arena, picture).unwrap();
    let reused = anim::assign(before, 0, 7, Some(first), picture, 12);
    let blank = anim::assign(&reused, 0, 9, None, picture, 12);
    SetExtension::set(picture, blank).apply(&mut arena).unwrap();
    (arena, picture, folder, first)
}

fn shadow() -> Draft {
    let mut draft = Draft::default();
    draft.add(Kind::Shadow, time(0));
    draft
        .stage_mut(0)
        .unwrap()
        .key(time(0), &[100., 6., 0., 0., 40., 60., 80.], Ease::Linear);
    draft
}

fn view(arena: &Arena, picture: EntityId, at: u32) -> FrameView {
    anim::frame_view(arena, picture, at, None, None).unwrap()
}

fn pixels(arena: &Arena, picture: EntityId, at: u32) -> Vec<u8> {
    composite::render_view(arena, picture, FULL, CLEAR, Some(&view(arena, picture, at)))
}

fn pixel(data: &[u8], x: usize, y: usize) -> [u8; 4] {
    data.as_chunks::<4>().0[y * 24 + x]
}

#[test]
fn folder_routing_follows_exposures_and_preserves_transparency_and_crop_borders() {
    let (mut arena, picture, folder, first) = scene();
    let source = doc::raster(&arena, first)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    shadow()
        .edit(&arena, picture, folder, "FX".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    {
        let mut export = FrameView::export_renderer(&arena, picture, CLEAR);
        for at in [0, 2, 4, 9, 8, 5, 11, 0] {
            let shown = view(&arena, picture, at);
            let image = pixels(&arena, picture, at);
            let output = export(&shown).unwrap();
            assert_eq!(output.bytes().unwrap(), image.as_slice());
            let crop = composite::render_view(&arena, picture, [8, 5, 10, 6], CLEAR, Some(&shown));
            assert_eq!(&crop[..4], &pixel(&image, 8, 5));
            assert_eq!(pixel(&image, 0, 0), [0; 4], "no paper at frame {at}");
            if at >= 9 {
                assert!(image.iter().all(|&b| b == 0));
            } else {
                let x = if (4..7).contains(&at) { 11 } else { 2 };
                assert_eq!(pixel(&image, x, 5), [240, 90, 20, 255]);
                assert_eq!(pixel(&image, x + 6, 5), [40, 60, 80, 255]);
            }
        }
    }
    assert_eq!(doc::raster(&arena, first).unwrap().bytes().unwrap(), source);
    doc::set(first, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert!(pixels(&arena, picture, 0).iter().all(|&v| v == 0));
    assert_eq!(pixel(&pixels(&arena, picture, 4), 17, 5), [40, 60, 80, 255]);
    doc::set(folder, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert!(pixels(&arena, picture, 4).iter().all(|&v| v == 0));
}

#[test]
fn a_mask_and_motion_shape_the_shadow_and_opacity_is_applied_once() {
    let (mut arena, picture, _, first) = scene();
    doc::new_mask(&arena, first, |x, _| if x < 4 { 1. } else { 0. })
        .unwrap()
        .0
        .apply(&mut arena)
        .unwrap();
    motion::key(
        &arena,
        first,
        time(0),
        &[(motion::POSITION_X, 2.), (motion::OPACITY, 0.5)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    shadow()
        .edit(&arena, picture, first, "FX".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let image = pixels(&arena, picture, 0);
    assert_eq!(pixel(&image, 4, 5), [240, 90, 20, 128]);
    assert_eq!(pixel(&image, 6, 5), [0; 4]);
    assert_eq!(pixel(&image, 10, 5), [40, 60, 80, 128]);
    assert_eq!(pixel(&image, 12, 5), [0; 4]);
}

#[test]
fn route_order_and_bypass_match_the_same_native_filters_in_preview_and_export() {
    let (mut arena, picture, _, first) = scene();
    let original = pixels(&arena, picture, 0);
    let mut draft = shadow();
    draft.add(Kind::Color, time(0));
    draft
        .stage_mut(1)
        .unwrap()
        .key(time(0), &[0., -100., 0.], Ease::Hold);
    let mut results = Vec::new();
    for action in 0..3 {
        if action == 1 {
            draft.swap(0, 1);
        }
        if action == 2 {
            draft.stage_mut(1).unwrap().enabled = false;
        }
        let mut expected = original.clone();
        let shadow = Filter::DropShadow {
            dx: 6.,
            dy: 0.,
            blur: 0.,
            opacity: 1.,
            rgb: [40, 60, 80],
        };
        let gray = Filter::HueSaturation {
            hue: 0.,
            saturation: -1.,
            luminosity: 0.,
        };
        if action == 0 {
            shadow.apply(&mut expected, 24, 16, None, [0, 0]);
        }
        gray.apply(&mut expected, 24, 16, None, [0, 0]);
        if action == 1 {
            shadow.apply(&mut expected, 24, 16, None, [0, 0]);
        }
        let mut preview = view(&arena, picture, 0);
        preview.preview_fx(first, draft.sample(time(0)));
        assert_eq!(
            composite::render_view(&arena, picture, FULL, CLEAR, Some(&preview)),
            expected
        );
        draft
            .edit(&arena, picture, first, "FX".into())
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(Draft::read(arena.get_by_id(first).unwrap()), draft);
        assert_eq!(pixels(&arena, picture, 0), expected);
        results.push(pixel(&expected, 8, 5));
    }
    assert_ne!(results[0], results[1]);
    assert_eq!(results[2], [0; 4]);
}

#[test]
fn one_undo_restores_the_layer_and_saved_effect_keys_follow_retiming() {
    let (mut arena, picture, folder, first) = scene();
    motion::key(
        &arena,
        first,
        time(0),
        &[(motion::POSITION_X, 1.)],
        Ease::Hold,
    )
    .apply(&mut arena)
    .unwrap();
    let before = pixels(&arena, picture, 2);
    let mut draft = Draft::default();
    draft.add(Kind::Glow, time(0));
    draft.add(Kind::Blur, time(0));
    let blur = draft.stage_mut(1).unwrap();
    blur.key(time(0), &[0.], Ease::Linear);
    blur.key(time(8), &[8.], Ease::Smooth);
    assert_eq!(blur.values(time(2)), [2.]);
    let mut undo = UndoStack::new();
    let edit = draft.edit(&arena, picture, first, "FX".into()).unwrap();
    undo.apply(&mut arena, edit).unwrap();
    let result = pixels(&arena, picture, 2);
    assert_ne!(result, before);
    undo.undo(&mut arena).unwrap();
    assert_eq!(pixels(&arena, picture, 2), before);
    assert!(
        Draft::read(arena.get_by_id(first).unwrap())
            .stages()
            .is_empty()
    );
    undo.redo(&mut arena).unwrap();
    assert_eq!(pixels(&arena, picture, 2), result);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let mut reopened = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(pixels(&reopened, picture, 2), result);
    let entity = reopened.get_by_id(first).unwrap();
    assert_eq!(Draft::read(entity), draft);
    assert!(
        entity
            .ext::<Animation>()
            .unwrap()
            .channel(motion::POSITION_X)
            .is_some()
    );
    anim::edit_timeline(&reopened, picture, 24, 12)
        .unwrap()
        .apply(&mut reopened)
        .unwrap();
    assert_eq!(pixels(&reopened, picture, 2), result);
    let later = Time::from_frames(8, Rate::FPS_24);
    assert_eq!(
        Draft::read(reopened.get_by_id(first).unwrap()).stages()[1].times(),
        [Time::ZERO, later]
    );
    doc::set(folder, picture::LOCKED, true)
        .apply(&mut reopened)
        .unwrap();
    assert!(
        Draft::default()
            .edit(&reopened, picture, first, "FX".into())
            .is_none()
    );
}

#[test]
fn stale_preparations_are_rejected_and_deleting_all_keys_releases_the_route() {
    let (mut arena, picture, folder, _) = scene();
    let mut draft = shadow();
    draft
        .stage_mut(0)
        .unwrap()
        .key(time(3), &[0., 6., 0., 0., 40., 60., 80.], Ease::Linear);
    draft
        .edit(&arena, picture, folder, "FX".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let mut screen = Compositor::new(picture);
    screen.set_view(Some(view(&arena, picture, 0)));
    screen.sync(&arena);
    let (prepared, _) = screen.prepare_frame(None, 1024 * 1024).unwrap();
    assert_eq!(screen.pixel(8, 5), Some([40, 60, 80, 255]));
    screen.set_view(Some(view(&arena, picture, 2)));
    assert!(!screen.show_prepared(&arena, &prepared));
    screen.sync(&arena);
    let shown = composite::render_view(
        &arena,
        picture,
        FULL,
        RenderOptions::default(),
        screen.view(),
    );
    assert_eq!(screen.display().0, shown);
    let neutral = view(&arena, picture, 3);
    assert!(neutral.fx.is_empty());
    let expected = pixels(&arena, picture, 3);
    draft.delete_key(0, time(3));
    draft.delete_key(0, time(0));
    assert!(draft.stages().is_empty());
    draft
        .edit(&arena, picture, folder, "FX".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(arena.get_by_id(folder).unwrap().property(ORDER).is_none());
    assert_eq!(pixels(&arena, picture, 0), expected);
    shadow()
        .edit(&arena, picture, folder, "FX".into())
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    motion::delete_all_keys(&arena, folder)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    assert!(view(&arena, picture, 0).fx.is_empty());
    assert_eq!(pixels(&arena, picture, 0), expected);
}

#[derive(Debug)]
struct Dab(EntityId);

impl composite::LiveStroke for Dab {
    fn layer(&self) -> EntityId {
        self.0
    }
    fn bounds(&self) -> Option<[i64; 4]> {
        Some([12, 11, 13, 12])
    }
    fn over(&self, x: i64, y: i64, under: [f32; 4]) -> [f32; 4] {
        if (x, y) == (12, 11) {
            [1., 0., 0., 1.]
        } else {
            under
        }
    }
}

#[test]
fn a_live_dab_and_its_displaced_shadow_appear_and_cancel_together() {
    for group in [false, true] {
        let (mut arena, picture, folder, first) = scene();
        let source = if group { folder } else { first };
        shadow()
            .edit(&arena, picture, source, "FX".into())
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        let mut screen = Compositor::new(picture);
        screen.set_view(Some(view(&arena, picture, 0)));
        screen.sync(&arena);
        let before = screen.display().0.to_vec();
        screen.set_live(&arena, Some(std::sync::Arc::new(Dab(first))));
        assert_eq!(screen.pixel(12, 11), Some([255, 0, 0, 255]));
        assert_eq!(screen.pixel(18, 11), Some([40, 60, 80, 255]));
        screen.set_live(&arena, None);
        assert_eq!(screen.display().0, before);
    }
}
