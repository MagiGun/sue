//! Existing actor timing must survive a round trip through World Space.
use super::*;
use crate::anim::{cadence, motion};
use crate::composite::{self, FrameView, RenderOptions};
use crate::three::{Placement, world};
use sue_core::{PixelFormat, RasterTile2D, SueFile, UndoStack};
use sue_model::{Animation, class, picture};

const SIZE: [u32; 2] = [96, 64];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

struct Cut {
    arena: Arena,
    picture: EntityId,
    folder: EntityId,
    first: EntityId,
    last: EntityId,
    camera: EntityId,
}

impl Cut {
    fn new() -> Self {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            paper: None,
            ..doc::NewPicture::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, picture, 12, 120)
            .apply(&mut arena)
            .unwrap();
        let mut sequence = anim::timeline(&arena, picture).unwrap().clone();
        let folder = anim::track_folder(&sequence.tracks[0]).unwrap();
        let [first, last] =
            [("12", RED, 5_i64, 6_i64), ("60", BLUE, 39, 17)].map(|(name, color, x, y)| {
                let tile =
                    RasterTile2D::from_bytes(6, 6, PixelFormat::Rgba8, color.repeat(36)).unwrap();
                let layer = Entity::new(name, tile)
                    .with_class(class::LAYER)
                    .with_property(picture::X, x)
                    .with_property(picture::Y, y);
                let id = layer.id();
                doc::landed(&arena, picture, Some(folder), layer)
                    .apply(&mut arena)
                    .unwrap();
                id
            });
        doc::set(last, picture::OPACITY, 0.5)
            .apply(&mut arena)
            .unwrap();
        for (frame, cel) in [
            (0, Some(first)),
            (60, Some(last)),
            (84, None),
            (96, Some(first)),
        ] {
            sequence = anim::assign(&sequence, 0, frame, cel, picture, 120);
        }
        let rate = sequence.rate;
        sequence.tracks[0].clips_mut()[1]
            .properties
            .set("test.note", "Keep this hold");
        anim::set(picture, sequence, "Keys")
            .apply(&mut arena)
            .unwrap();
        let cadence = cadence::Request {
            tracks: vec![0],
            frames: 0..120,
            drawings: Some(6),
            motion: Some(6),
            respace: false,
        };
        cadence::plan(&arena, picture, &cadence)
            .unwrap()
            .edit
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        for (frame, x, opacity) in [(0, 2., 0.5), (12, 2., 0.5), (60, 12., 0.25)] {
            motion::key(
                &arena,
                folder,
                Time::from_frames(frame, rate),
                &[
                    (motion::POSITION_X, x),
                    (motion::POSITION_Y, 3.),
                    (motion::OPACITY, opacity),
                ],
                motion::Ease::Linear,
            )
            .apply(&mut arena)
            .unwrap();
        }
        // Creating a camera with a cel picked must not turn that camera
        // into a third drawing or change which track owns the two keys.
        let (mut create, camera) = world::create(&arena, picture, Some(first)).unwrap();
        create.apply(&mut arena).unwrap();
        assert_eq!(doc::folder_of(&arena, camera), None);
        assert_eq!(anim::cels(&arena, picture, folder), [first, last]);
        Self {
            arena,
            picture,
            folder,
            first,
            last,
            camera,
        }
    }

    fn sequence(&self) -> &Sequence {
        anim::timeline(&self.arena, self.picture).unwrap()
    }

    fn curves(&self) -> &Animation {
        self.arena
            .get_by_id(self.folder)
            .unwrap()
            .ext::<Animation>()
            .unwrap()
    }

    fn frame(&self, frame: u32) -> FrameView {
        setup::frame_view(&self.arena, self.picture, frame, None, None).unwrap()
    }

    fn shot(&self, frame: u32) -> RasterTile2D {
        world::render(
            &self.arena,
            self.picture,
            self.camera,
            &world::home(),
            SIZE,
            Some(&self.frame(frame)),
            false,
        )
        .unwrap()
    }

    fn flat(&self, frame: u32) -> RasterTile2D {
        composite::flatten_view(
            &self.arena,
            self.picture,
            RenderOptions {
                paper: false,
                drafts: false,
            },
            Some(&self.frame(frame)),
        )
        .unwrap()
    }

    fn attach(&self) -> doc::Edit {
        world::attach(&self.arena, self.picture, self.camera, self.folder).unwrap()
    }

    fn invalid(&self) {
        assert!(!world::can_attach(
            &self.arena,
            self.picture,
            self.camera,
            self.folder
        ));
        assert!(world::attach(&self.arena, self.picture, self.camera, self.folder).is_err());
        assert_eq!(world::owner(&self.arena, self.folder), None);
    }
}

fn pixel(tile: &RasterTile2D, x: usize, y: usize) -> [u8; 4] {
    tile.bytes().unwrap().as_chunks::<4>().0[y * SIZE[0] as usize + x]
}

#[test]
fn back_and_forth_at_12_60_12_keeps_the_original_drawing_offsets_keys_and_masks() {
    let mut cut = Cut::new();
    let (mut mask, _) =
        doc::new_mask(&cut.arena, cut.first, |x, _| if x == 5 { 0. } else { 1. }).unwrap();
    mask.apply(&mut cut.arena).unwrap();
    let before = cut.sequence().clone();
    let curves = cut.curves().clone();
    let originals = [cut.first, cut.last].map(|id| doc::raster(&cut.arena, id).unwrap().clone());
    let reference = [12, 60].map(|frame| cut.flat(frame));
    let mut history = UndoStack::new();
    let edit = cut.attach();
    history.apply(&mut cut.arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    assert_eq!(
        world::members(&cut.arena, cut.picture, cut.camera),
        [cut.folder]
    );
    assert!(!world::is_live_plane(&cut.arena, cut.folder));
    assert_eq!(cut.sequence(), &before);
    assert_eq!(cut.curves(), &curves);
    for (i, frame) in [(0, 12), (1, 60), (0, 12)] {
        let id = [cut.first, cut.last][i];
        let inactive = [cut.last, cut.first][i];
        let [x, y] = [[9, 11], [53, 22]][i];
        let frame_view = cut.frame(frame);
        let shot = cut.shot(frame);
        assert_eq!(pixel(&shot, x, y), [[255, 0, 0, 128], [0, 0, 255, 32]][i]);
        assert_eq!(shot.bytes(), reference[i].bytes());
        assert_eq!(cut.flat(frame).bytes(), shot.bytes());
        assert_eq!(world::member(&cut.arena, id), cut.folder);
        assert_eq!(
            cels::held(&cut.arena, cut.picture, cut.folder, frame),
            Some(id)
        );
        assert!(
            doc::raster(&cut.arena, id)
                .unwrap()
                .shares_pixels_with(&originals[i])
        );
        let pick = world::render::pick(
            &cut.arena,
            cut.picture,
            cut.camera,
            &world::home(),
            [x as f32 + 0.5, y as f32 + 0.5],
            Some(&frame_view),
            false,
        )
        .unwrap();
        assert_eq!(pick.id, id);
        assert!(!pick.blank);
        assert!(
            world::render::drawing(
                &cut.arena,
                cut.camera,
                inactive,
                &world::home(),
                Some(&frame_view)
            )
            .is_none()
        );
        let map = world::render::drawing(
            &cut.arena,
            cut.camera,
            id,
            &world::home(),
            Some(&frame_view),
        )
        .unwrap();
        let center = map.center().unwrap();
        assert!(
            (center[0] - x as f32 - 1.).abs() < 0.01 && (center[1] - y as f32 - 1.).abs() < 0.01
        );
    }
    assert_eq!(pixel(&cut.shot(12), 7, 11), [0; 4]);
    assert_eq!(cels::held(&cut.arena, cut.picture, cut.folder, 84), None);
    assert!(cut.shot(84).bytes().unwrap().iter().all(|&v| v == 0));
    assert_eq!(
        cels::held(&cut.arena, cut.picture, cut.folder, 96),
        Some(cut.first)
    );
    assert!(
        world::render::drawing(&cut.arena, cut.camera, cut.last, &world::home(), None).is_none()
    );
    let detach = world::detach(&cut.arena, cut.camera, cut.folder).unwrap();
    history.apply(&mut cut.arena, detach).unwrap();
    assert_eq!(world::owner(&cut.arena, cut.first), None);
    assert_eq!(cut.flat(12), reference[0]);
    assert_eq!(cut.flat(60), reference[1]);
    assert_eq!(cut.sequence(), &before);
    assert_eq!(cut.curves(), &curves);
    history.undo(&mut cut.arena).unwrap();
    assert_eq!(world::owner(&cut.arena, cut.last), Some(cut.camera));
    history.undo(&mut cut.arena).unwrap();
    assert_eq!(world::owner(&cut.arena, cut.last), None);
    history.redo(&mut cut.arena).unwrap();
    assert_eq!(cut.shot(60), reference[1]);
    history.redo(&mut cut.arena).unwrap();
    assert_eq!(cut.sequence(), &before);
    assert_eq!(cut.curves(), &curves);
}

#[test]
fn only_the_track_accepts_placement_and_reopening_preserves_native_keys() {
    let mut cut = Cut::new();
    let before = cut.sequence().clone();
    let original = cut.curves().clone();
    for id in [cut.first, cut.last] {
        assert!(!world::can_attach(&cut.arena, cut.picture, cut.camera, id));
        assert!(world::attach(&cut.arena, cut.picture, cut.camera, id).is_err());
    }
    cut.attach().apply(&mut cut.arena).unwrap();
    let placement = Placement {
        position: [0.75, 0., 0.],
        ..Placement::default()
    };
    assert!(world::place(&cut.arena, cut.camera, cut.first, &placement).is_err());
    assert!(world::detach(&cut.arena, cut.camera, cut.last).is_err());
    assert!(world::set_plane_facing(&cut.arena, cut.camera, cut.first, Some(true)).is_err());
    assert!(!cels::can_convert(
        &cut.arena,
        cut.picture,
        cut.camera,
        cut.folder
    ));
    let time = Time::from_frames(60, before.rate);
    motion::key_placement(
        &cut.arena,
        cut.folder,
        time,
        &placement,
        motion::Ease::Linear,
    )
    .apply(&mut cut.arena)
    .unwrap();
    assert!(motion::placement_keyed(&cut.arena, cut.folder));
    for name in [motion::POSITION_X, motion::POSITION_Y, motion::OPACITY] {
        assert_eq!(cut.curves().channel(name), original.channel(name));
    }
    let authored = cut.curves().clone();
    let mut file = SueFile::new();
    file.set_arena(&cut.arena);
    cut.arena = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert_eq!(cut.sequence(), &before);
    assert_eq!(cut.curves(), &authored);
    assert_eq!(world::owner(&cut.arena, cut.last), Some(cut.camera));
    assert_eq!(pixel(&cut.shot(60), 69, 22), [0, 0, 255, 32]);
    world::detach(&cut.arena, cut.camera, cut.folder)
        .unwrap()
        .apply(&mut cut.arena)
        .unwrap();
    assert_eq!(cut.curves(), &authored);
    assert_eq!(pixel(&cut.flat(60), 53, 22), [0, 0, 255, 32]);
    cut.attach().apply(&mut cut.arena).unwrap();
    assert_eq!(pixel(&cut.shot(60), 69, 22), [0, 0, 255, 32]);
}

#[test]
fn moving_the_track_or_hiding_its_parent_never_breaks_the_original_hold() {
    let mut cut = Cut::new();
    let before = cut.sequence().clone();
    let (mut wrap, group) = doc::new_folder(&cut.arena, cut.picture, Some(cut.folder), true);
    wrap.apply(&mut cut.arena).unwrap();
    let (mut add, second) = world::create(&cut.arena, cut.picture, Some(cut.folder)).unwrap();
    add.apply(&mut cut.arena).unwrap();
    assert_eq!(doc::folder_of(&cut.arena, second), Some(group));
    assert_eq!(
        anim::cels(&cut.arena, cut.picture, cut.folder),
        [cut.first, cut.last]
    );
    let mut hide = doc::set(group, picture::VISIBLE, false);
    hide.apply(&mut cut.arena).unwrap();
    cut.invalid();
    hide.revert(&mut cut.arena).unwrap();
    cut.attach().apply(&mut cut.arena).unwrap();
    assert_eq!(pixel(&cut.shot(12), 9, 11), [255, 0, 0, 128]);
    hide.apply(&mut cut.arena).unwrap();
    assert!(cut.shot(12).bytes().unwrap().iter().all(|&v| v == 0));
    assert!(
        world::render::drawing(
            &cut.arena,
            cut.camera,
            cut.first,
            &world::home(),
            Some(&cut.frame(12))
        )
        .is_none()
    );
    let mut release = world::detach(&cut.arena, cut.camera, cut.folder).unwrap();
    release.apply(&mut cut.arena).unwrap();
    assert_eq!(world::owner(&cut.arena, cut.first), None);
    release.revert(&mut cut.arena).unwrap();
    hide.revert(&mut cut.arena).unwrap();
    let mut move_out = doc::set_folder(&cut.arena, cut.folder, None).unwrap();
    move_out.apply(&mut cut.arena).unwrap();
    assert_eq!(pixel(&cut.shot(60), 53, 22), [0, 0, 255, 32]);
    assert_eq!(world::owner(&cut.arena, cut.first), Some(cut.camera));
    assert_eq!(cut.sequence(), &before);
    let mut move_cel = doc::set_folder(&cut.arena, cut.last, Some(group)).unwrap();
    move_cel.apply(&mut cut.arena).unwrap();
    assert_eq!(world::owner(&cut.arena, cut.last), None);
    assert_eq!(cels::held(&cut.arena, cut.picture, cut.folder, 60), None);
    assert!(cut.shot(60).bytes().unwrap().iter().all(|&v| v == 0));
    move_cel.revert(&mut cut.arena).unwrap();
    assert_eq!(pixel(&cut.shot(60), 53, 22), [0, 0, 255, 32]);
}

#[test]
fn invalid_membership_duplicate_rows_or_foreign_keys_cannot_steal_an_exposure() {
    let mut cut = Cut::new();
    let before = cut.sequence().clone();
    let mut queued = cut.attach();
    let mut moved = doc::set_folder(&cut.arena, cut.last, None).unwrap();
    moved.apply(&mut cut.arena).unwrap();
    cut.invalid();
    assert!(queued.apply(&mut cut.arena).is_err());
    assert_eq!(world::owner(&cut.arena, cut.first), None);
    moved.revert(&mut cut.arena).unwrap();
    for mut malformed in [
        {
            let mut sequence = before.clone();
            sequence.tracks[0].locked = true;
            sequence
        },
        {
            let mut sequence = before.clone();
            sequence.tracks.push(sequence.tracks[0].clone());
            sequence
        },
        {
            let mut sequence = before.clone();
            let clips = sequence.tracks[0].clips_mut();
            clips[1].start = clips[0].start;
            sequence
        },
        anim::assign(&before, 0, 60, Some(cut.camera), cut.picture, 120),
    ]
    .map(|sequence| anim::set(cut.picture, sequence, "Malformed"))
    {
        malformed.apply(&mut cut.arena).unwrap();
        cut.invalid();
        malformed.revert(&mut cut.arena).unwrap();
    }
    let (mut nested, _) = doc::new_folder(&cut.arena, cut.picture, Some(cut.folder), false);
    nested.apply(&mut cut.arena).unwrap();
    cut.invalid();
    nested.revert(&mut cut.arena).unwrap();
    let (mut vector, _) =
        doc::add_vector_layer(&cut.arena, cut.picture, Some(cut.folder), "Ink".into()).unwrap();
    vector.apply(&mut cut.arena).unwrap();
    cut.invalid();
    vector.revert(&mut cut.arena).unwrap();
    assert_eq!(cut.sequence(), &before);
    assert!(world::can_attach(
        &cut.arena,
        cut.picture,
        cut.camera,
        cut.folder
    ));
}

#[test]
fn a_locked_alternate_take_protects_the_shared_folder() {
    let mut cut = Cut::new();
    let original = cut.sequence().clone();
    setup::create_timeline(
        &cut.arena,
        cut.picture,
        12,
        120,
        &setup::Settings::named("Other"),
    )
    .apply(&mut cut.arena)
    .unwrap();
    anim::set(cut.picture, original.clone(), "Original")
        .apply(&mut cut.arena)
        .unwrap();
    let other = setup::timelines(&cut.arena, cut.picture)
        .into_iter()
        .find_map(|item| item.aside)
        .unwrap();
    let mut aside = anim::timeline(&cut.arena, other).unwrap().clone();
    assert!(world::can_attach(
        &cut.arena,
        cut.picture,
        cut.camera,
        cut.folder
    ));
    aside.tracks[0].locked = true;
    anim::set(other, aside, "Locked take")
        .apply(&mut cut.arena)
        .unwrap();
    cut.invalid();
    assert_eq!(cut.sequence(), &original);
}

#[test]
fn editing_a_hold_updates_the_retained_camera_and_undo_restores_only_that_drawing() {
    let mut cut = Cut::new();
    let before = cut.sequence().clone();
    cut.attach().apply(&mut cut.arena).unwrap();
    let mut screen = composite::Compositor::new(cut.picture);
    let mut draw = |cut: &Cut, frame| {
        let view = cut.frame(frame);
        let fresh = composite::render_view(
            &cut.arena,
            cut.picture,
            [0, 0, SIZE[0], SIZE[1]],
            RenderOptions::default(),
            Some(&view),
        );
        // The display includes a checkerboard. Compare the retained
        // screen with an independent, cold screen, and keep the actual
        // RGBA export for the transparent gap and exposure assertions.
        let mut cold = composite::Compositor::new(cut.picture);
        cold.set_view(Some(view.clone()));
        cold.sync(&cut.arena);
        screen.set_view(Some(view));
        screen.sync(&cut.arena);
        let retained = screen.display().0;
        let expected = cold.display().0;
        assert_eq!(retained.len(), fresh.len(), "frame {frame}");
        assert_eq!(expected.len(), fresh.len(), "frame {frame}");
        for (index, (a, b)) in retained
            .as_chunks::<4>()
            .0
            .iter()
            .zip(expected.as_chunks::<4>().0)
            .enumerate()
        {
            assert_eq!(a, b, "frame {frame} at pixel {index}");
        }
        fresh
    };
    let red = draw(&cut, 12);
    let blue = draw(&cut, 60);
    assert_ne!(red, blue);
    assert_eq!(draw(&cut, 12), red);
    let held = cels::held(&cut.arena, cut.picture, cut.folder, 12).unwrap();
    let mut recolor = doc::rewrite(&cut.arena, held, "Change ink", |bytes, _, _| {
        bytes.as_chunks_mut::<4>().0.fill([0, 255, 0, 255]);
    })
    .unwrap()
    .unwrap();
    recolor.apply(&mut cut.arena).unwrap();
    let green = draw(&cut, 12);
    assert_ne!(green, red);
    assert_eq!(pixel(&cut.shot(12), 9, 11), [0, 255, 0, 128]);
    assert_eq!(draw(&cut, 60), blue);
    assert!(draw(&cut, 84).iter().all(|&value| value == 0));
    assert_eq!(pixel(&cut.shot(96), 19, 11), [0, 255, 0, 64]);
    assert_eq!(draw(&cut, 12), green);
    recolor.revert(&mut cut.arena).unwrap();
    assert_eq!(draw(&cut, 12), red);
    assert_eq!(draw(&cut, 60), blue);
    assert_eq!(cut.sequence(), &before);
}
