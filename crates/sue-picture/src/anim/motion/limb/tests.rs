use super::*;
use crate::anim::{
    editing::{Selection, range},
    motion,
};
use crate::composite::{Compositor, RenderOptions};
use sue_core::{Rate, ReversibleTransaction, SueFile, txn::SetProperty};

const SIZE: [u32; 2] = [160, 144];
const REST: [Point; 3] = [[28., 44.], [68., 44.], [108., 44.]];
const UPPER: [u8; 4] = [156, 81, 40, 255];
const LOWER: [u8; 4] = [45, 68, 187, 255];
const END: [u8; 4] = [222, 72, 112, 255];

fn at(frame: i64) -> Time {
    Time::from_frames(frame, Rate::new(12, 1))
}

fn near(a: Point, b: Point) {
    assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4, "{a:?} != {b:?}");
}

fn dot(arena: &mut Arena, layer: EntityId, x: i32, tint: [u8; 4]) {
    doc::rewrite(arena, layer, "Ink", |pixels, width, _| {
        for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = (i as u32 % width) as i32 - x;
            let dy = (i as u32 / width) as i32 - 44;
            if dx * dx + dy * dy < 25 {
                pixel.copy_from_slice(&tint);
            }
        }
    })
    .unwrap()
    .unwrap()
    .apply(arena)
    .unwrap();
}

fn character(animated: bool) -> (Arena, EntityId, Parts) {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let upper = doc::layers(&arena, picture).last().unwrap().id;
    let mut add = |name: &str| {
        let (mut spawn, id) =
            doc::add_raster_layer(&arena, picture, None, name.to_owned(), None).unwrap();
        spawn.apply(&mut arena).unwrap();
        id
    };
    let lower = add("Forearm");
    let hand = add("Hand");
    dot(&mut arena, upper, 48, UPPER);
    dot(&mut arena, lower, 88, LOWER);
    dot(&mut arena, hand, 116, END);
    if animated {
        setup::create_timeline(&arena, picture, 12, 25, &setup::Settings::named("Reach"))
            .apply(&mut arena)
            .unwrap();
    }
    (
        arena,
        picture,
        Parts {
            upper,
            lower,
            end: Some(hand),
        },
    )
}

fn draft(arena: &Arena, picture: EntityId, parts: Parts) -> Rig {
    let mut rig = Rig::open(arena, picture, parts.upper).unwrap();
    rig.assign(arena, parts).unwrap();
    for (i, p) in REST.into_iter().enumerate() {
        assert!(rig.bind(i, p));
    }
    let pose = Targets {
        goal: [68., 84.],
        twist: 90.,
        ..Targets::neutral(REST)
    };
    assert!(rig.key(at(12), pose, Ease::Linear));
    rig
}

fn bytes(arena: &Arena) -> Vec<u8> {
    let mut writer = sue_core::codec::Writer::new();
    arena.encode(&mut writer);
    writer.into_bytes()
}

fn apply(arena: &mut Arena, mut edit: Edit) {
    let before = bytes(arena);
    edit.apply(arena).unwrap();
    let changed = bytes(arena);
    assert!(before != changed);
    edit.revert(arena).unwrap();
    assert!(before == bytes(arena));
    edit.apply(arena).unwrap();
    assert!(changed == bytes(arena));
}

fn pixel(data: &[u8], x: usize, y: usize) -> &[u8] {
    let start = (y * SIZE[0] as usize + x) * 4;
    &data[start..start + 4]
}

fn render(arena: &Arena, picture: EntityId, view: &FrameView) -> Vec<u8> {
    composite::render_view(
        arena,
        picture,
        [0, 0, SIZE[0], SIZE[1]],
        RenderOptions::default(),
        Some(view),
    )
}

#[test]
fn inverse_maps_and_lengths_hold_through_both_bend_sides_and_singularities() {
    for rest in [
        REST,
        [[15., 75.], [15., 95.], [65., 100.]],
        [[50., 20.], [60., 5.], [50., 20.]],
        [[125., 75.], [20., 56.], [28., 36.]],
    ] {
        let neutral = solve(rest, Targets::neutral(rest), 180., true).unwrap();
        for (i, p) in rest.iter().enumerate() {
            near(*p, neutral.joints[i]);
            assert!(neutral.map(*p, i).is_none());
        }
        for flip in [false, true] {
            for goal in [rest[0], [0., 0.], [999., 1500.], [-5., 12.], [165., 89.]] {
                for limit in [0., 50., 145., 180.] {
                    let pose = Targets {
                        goal,
                        flip,
                        ..Targets::neutral(rest)
                    };
                    let result = solve(rest, pose, limit, true).unwrap();
                    assert!(result.bend.abs() <= limit + 1e-5);
                    for i in 0..2 {
                        let [a, b, c, d, x, y] = result
                            .map(rest[i], i)
                            .unwrap_or([1., 0., 0., 1., 0., 0.])
                            .map(f64::from);
                        assert!((a * d - b * c - 1.).abs() < 1e-6);
                        for (j, p) in rest.iter().enumerate().skip(i).take(2) {
                            let [u, v] = result.joints[j];
                            near([a * u + b * v + x, c * u + d * v + y], *p);
                        }
                    }
                }
            }
        }
    }
    let neutral = Targets::neutral(REST);
    assert!(solve(REST, neutral, f64::NAN, true).is_none());
    assert!(solve([REST[0]; 3], neutral, 180., true).is_none());
    assert!(
        solve(
            REST,
            Targets {
                goal: [f64::INFINITY, 0.],
                ..neutral
            },
            180.,
            true
        )
        .is_none()
    );
}

#[test]
fn bend_side_reach_limit_and_planted_foot_are_independent() {
    let target = Targets {
        goal: [68., 84.],
        ..Targets::neutral(REST)
    };
    let left = solve(REST, target, 180., true).unwrap();
    near(left.joints[1], [28., 84.]);
    near(left.joints[2], target.goal);
    let right = solve(
        REST,
        Targets {
            flip: true,
            ..target
        },
        180.,
        true,
    )
    .unwrap();
    near(right.joints[1], [68., 44.]);
    assert!((right.rotations[2] - 90.).abs() < 1e-6);
    let locked = solve(
        REST,
        Targets {
            flip: true,
            twist: 20.,
            ..target
        },
        60.,
        false,
    )
    .unwrap();
    assert!(!locked.reached);
    assert!((locked.bend.abs() - 60.).abs() < 1e-6);
    assert_eq!(locked.rotations[2], 20.);
}

#[test]
fn draft_render_playback_export_reopen_and_atomic_undo_agree() {
    let (mut arena, picture, parts) = character(true);
    let source = bytes(&arena);
    let before = anim::frame_view(&arena, picture, 0, None, None).unwrap();
    let still = render(&arena, picture, &before);
    let rig = draft(&arena, picture, parts);
    let mut preview = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    rig.preview(&arena, &mut preview, at(12), false);
    let (image, size) = composite::preview_frame(&arena, picture, SIZE, &preview, None).unwrap();
    assert_eq!(size, SIZE);
    assert_eq!(pixel(&image, 28, 64), UPPER);
    assert_eq!(pixel(&image, 48, 84), LOWER);
    assert_eq!(pixel(&image, 68, 92), END);
    assert!(bytes(&arena) == source);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let loaded = SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    let rig = Rig::open(&loaded, picture, parts.end.unwrap()).unwrap();
    assert_eq!(rig.parts(), parts);
    assert_eq!(rig.times(), [at(0), at(12)]);
    assert!(rig.edit(&loaded).unwrap().is_none());
    assert_eq!(motion::key_times(&loaded, parts.upper), rig.times());
    assert!(motion::key_times(&loaded, parts.lower).is_empty());
    let mut display = Compositor::new(picture);
    for frame in [0, 6, 12, 18, 12, 3, 0, 12] {
        let mut view = anim::frame_view(&loaded, picture, frame, None, None).unwrap();
        let actual = render(&loaded, picture, &view);
        if frame == 0 {
            assert!(actual == still);
            assert!(view.moves.is_empty());
        }
        if frame >= 12 {
            assert!(actual == image);
        }
        if frame == 6 {
            let pose = rig.solved(at(6)).unwrap();
            near(pose.joints[2], [88., 64.]);
            let map = view.sample_map(&loaded, parts.lower).unwrap();
            near(map.at([88., 64.]).map(f64::from), REST[2]);
        }
        let export =
            composite::flatten_view(&loaded, picture, RenderOptions::default(), Some(&view))
                .unwrap();
        assert!(export.bytes().unwrap() == actual);
        display.set_view(Some(view.clone()));
        display.sync(&loaded);
        assert!(display.display().0 == actual);
        rig.preview(&loaded, &mut view, at(i64::from(frame)), true);
        assert!(render(&loaded, picture, &view) == still);
    }
}

#[test]
fn keyed_parent_and_layer_animation_compose_without_replacing_local_channels() {
    let (mut arena, picture, parts) = character(false);
    let (mut add, folder) = doc::new_folder(&arena, picture, None, false);
    add.apply(&mut arena).unwrap();
    for id in parts.all() {
        doc::set_folder(&arena, id, Some(folder))
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    setup::create_timeline(&arena, picture, 12, 25, &setup::Settings::named("Walk"))
        .apply(&mut arena)
        .unwrap();
    motion::key(
        &arena,
        folder,
        at(0),
        &[(motion::POSITION_X, 7.)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    motion::key(
        &arena,
        parts.upper,
        at(0),
        &[(motion::POSITION_X, 2.)],
        Ease::Linear,
    )
    .apply(&mut arena)
    .unwrap();
    let original = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    let rig = draft(&arena, picture, parts);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    let sample = view.sample_map(&arena, parts.upper).unwrap();
    near(sample.at([35., 66.]).map(f64::from), [48., 44.]);
    let output = render(&arena, picture, &view);
    assert_eq!(pixel(&output, 55, 84), LOWER);
    let opened = Rig::open(&arena, picture, parts.lower).unwrap();
    let edit = opened.unbind(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert_eq!(
        anim::frame_view(&arena, picture, 12, None, None).unwrap(),
        original
    );
    assert!(keyframes_on(arena.get_by_id(parts.upper).unwrap()));
    assert_eq!(motion::key_times(&arena, parts.upper), [at(0)]);
    assert_eq!(backlink(&arena, parts.lower), None);
    assert_eq!(backlink(&arena, parts.end.unwrap()), None);
}

#[test]
fn first_pose_creates_a_timeline_and_easing_never_interpolates_a_flip() {
    let (mut arena, picture, parts) = character(false);
    let mut rig = draft(&arena, picture, parts);
    let mut target = rig.targets(at(12));
    target.flip = true;
    assert!(rig.key(at(12), target, Ease::Linear));
    assert!(!rig.targets(at(11)).flip);
    assert!(rig.targets(at(12)).flip);
    assert!(rig.set_ease(at(0), Ease::Hold));
    near(rig.targets(at(8)).goal, REST[2]);
    assert!(rig.set_ease(at(0), Ease::Linear));
    assert!(rig.move_key(at(12), at(8)));
    assert!(!rig.move_key(at(8), at(0)));
    near(rig.targets(at(4)).goal, [88., 64.]);
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let seq = anim::timeline(&arena, picture).unwrap();
    assert_eq!(seq.rate, Rate::new(motion::pins::START_FPS, 1));
    assert!(setup::track_of_layer(seq, parts.upper).is_some());
    let mut rig = Rig::open(&arena, picture, parts.lower).unwrap();
    assert_eq!(rig.times(), [at(0), at(8)]);
    for time in rig.times() {
        assert!(rig.delete_key(time));
    }
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(!keyframes_on(arena.get_by_id(parts.upper).unwrap()));
    assert!(Rig::open(&arena, picture, parts.lower).unwrap().saved());
}

#[test]
fn a_single_duplicated_part_cannot_hijack_a_sibling_or_a_linked_limb() {
    let (mut arena, picture, parts) = character(true);
    let edit = draft(&arena, picture, parts).edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let (mut clone, other) = doc::duplicate(&arena, picture, parts.upper).unwrap();
    clone.apply(&mut arena).unwrap();
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    assert!(view.warp(&arena, other).is_none());
    assert_eq!(owner(&arena, parts.lower), Some(parts.upper));
    let orphan = Rig::open(&arena, picture, other).unwrap();
    assert!(!orphan.linked());
    assert!(orphan.edit(&arena).is_err());
    let edit = orphan.unbind(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert_eq!(owner(&arena, parts.lower), Some(parts.upper));
    let (mut clone, ids) =
        doc::duplicate_layers(&arena, picture, &parts.all().collect::<Vec<_>>()).unwrap();
    clone.apply(&mut arena).unwrap();
    let copy = Rig::open(&arena, picture, ids[0]).unwrap();
    assert!(copy.linked());
    assert!(copy.parts().all().all(|id| ids.contains(&id)));
    assert!(
        copy.parts()
            .all()
            .all(|id| !parts.all().any(|old| old == id))
    );
}

#[test]
fn missing_parts_suspend_motion_and_locked_stale_or_malformed_drafts_are_safe() {
    let (mut arena, picture, parts) = character(true);
    let mut rig = draft(&arena, picture, parts);
    assert!(!rig.bind(0, [0., f64::NAN]));
    assert!(!rig.key(
        at(1),
        Targets {
            twist: f64::INFINITY,
            ..Targets::neutral(REST)
        },
        Ease::Smooth
    ));
    let edit = rig.edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    assert!(rig.edit(&arena).is_err());
    let mut remove = doc::delete(parts.lower);
    remove.apply(&mut arena).unwrap();
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    assert!(view.moves.is_empty());
    let orphan = Rig::open(&arena, picture, parts.upper).unwrap();
    assert!(!orphan.linked());
    remove.revert(&mut arena).unwrap();
    let mut lock = SetProperty::new(parts.lower, picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(Rig::open(&arena, picture, parts.upper).is_err());
    lock.revert(&mut arena).unwrap();
    let mut off = motion::enable_keyframes(parts.upper, false);
    off.apply(&mut arena).unwrap();
    assert!(Rig::open(&arena, picture, parts.upper).is_err());
    assert!(
        anim::frame_view(&arena, picture, 12, None, None)
            .unwrap()
            .moves
            .is_empty()
    );
    off.revert(&mut arena).unwrap();
    SetProperty::new(parts.upper, BIND, Value::List(vec![Value::Int(999)]))
        .apply(&mut arena)
        .unwrap();
    assert!(Rig::open(&arena, picture, parts.upper).is_err());
    assert!(
        anim::frame_view(&arena, picture, 12, None, None)
            .unwrap()
            .moves
            .is_empty()
    );
}

#[test]
fn timeline_repeat_and_key_paste_respect_the_owner() {
    let (mut arena, picture, parts) = character(true);
    let edit = draft(&arena, picture, parts).edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let seq = anim::timeline(&arena, picture).unwrap();
    let selection = Selection::dragged(
        vec![setup::track_of_layer(seq, parts.upper).unwrap()],
        0,
        12,
    );
    let cycle = range::Cycle {
        copies: 1,
        ping_pong: true,
    };
    let edit = range::change(&arena, picture, &selection, range::Operation::Repeat(cycle))
        .unwrap()
        .unwrap();
    apply(&mut arena, edit);
    let rig = Rig::open(&arena, picture, parts.upper).unwrap();
    near(rig.targets(at(15)).goal, rig.targets(at(9)).goal);
    let keys = motion::copy_keys(&arena, parts.upper, Rate::new(12, 1), 0, 13);
    assert_eq!(keys.len(), 12);
    assert!(motion::paste_keys(&arena, parts.lower, Rate::new(12, 1), 0, &keys).is_none());
    let edit = motion::move_key(&arena, parts.upper, at(12), at(10)).unwrap();
    apply(&mut arena, edit);
    assert!(
        Rig::open(&arena, picture, parts.upper)
            .unwrap()
            .times()
            .contains(&at(10))
    );
}

#[test]
fn new_owner_track_moves_masked_folder_members_and_a_vector_forearm() {
    use crate::{brush::Tip, vector::figure_line};
    let (mut arena, picture, original) = character(true);
    let (mut mask, _) =
        doc::new_mask(&arena, original.upper, |x, _| if x < 48 { 1. } else { 0. }).unwrap();
    mask.apply(&mut arena).unwrap();
    let (mut add, upper) = doc::new_folder(&arena, picture, Some(original.upper), true);
    add.apply(&mut arena).unwrap();
    let ink = figure_line(
        &[[78., 44.], [98., 44.]],
        Tip {
            size: 6.,
            ..Tip::default()
        },
        [[0.; 3], [1.; 3]],
        false,
    );
    let (mut add, lower) =
        doc::add_vector_lines(&arena, picture, None, "Sleeve".into(), &[ink]).unwrap();
    add.apply(&mut arena).unwrap();
    let parts = Parts {
        upper,
        lower,
        end: None,
    };
    let source = doc::raster(&arena, lower)
        .unwrap()
        .bytes()
        .unwrap()
        .to_vec();
    let seq = anim::timeline(&arena, picture).unwrap();
    assert!(setup::track_of_layer(seq, upper).is_none());
    let edit = draft(&arena, picture, parts).edit(&arena).unwrap().unwrap();
    apply(&mut arena, edit);
    let seq = anim::timeline(&arena, picture).unwrap();
    assert!(setup::track_of_layer(seq, upper).is_some());
    let view = anim::frame_view(&arena, picture, 12, None, None).unwrap();
    let image = render(&arena, picture, &view);
    assert_eq!(pixel(&image, 28, 62), UPPER);
    assert_eq!(pixel(&image, 28, 66), [255; 4]);
    assert_ne!(pixel(&image, 48, 84), [255; 4]);
    assert!(doc::raster(&arena, lower).unwrap().bytes().unwrap() == source);
    let reopened = Rig::open(&arena, picture, original.upper).unwrap();
    assert_eq!(reopened.parts(), parts);
}
