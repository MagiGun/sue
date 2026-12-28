//! Scrub a real keyed figure with the lens held still. No model or
//! camera edits are needed to move the mesh or a prop in its hand.

use super::{Camera, FRAME, FrameView, Placement, View3D, pick};
use crate::anim::{
    self,
    motion::{self, Ease, figure as keys},
    setup,
};
use crate::composite::{self, Compositor, RenderOptions};
use crate::three::{self, scene::Grab, world};
use crate::{doc, figure};
use sue_core::{Arena, EntityId, Rate, ReversibleTransaction, Time};

const SIZE: [u32; 2] = [192, 144];
const WRIST: usize = 10;

fn time(number: i64) -> Time {
    Time::from_frames(number, Rate::new(12, 1))
}

fn frame(arena: &Arena, picture: EntityId, number: u32) -> FrameView {
    anim::frame_view(arena, picture, number, None, Some(false)).unwrap()
}

fn scene() -> (Arena, EntityId, EntityId) {
    let mut arena = Arena::new();
    let (mut make, picture) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    let model = figure::new_model("Actor");
    let (mut make, actor) = three::new_layer(&arena, picture, None, "Actor", model).unwrap();
    make.apply(&mut arena).unwrap();
    setup::create_timeline(&arena, picture, 12, 12, &setup::Settings::named("Reach"))
        .apply(&mut arena)
        .unwrap();
    (arena, picture, actor)
}

fn reach(arena: &mut Arena, actor: EntityId) -> doc::Edit {
    let mut sample = keys::current(arena, actor, time(0)).unwrap();
    keys::key(arena, actor, time(0), &sample, Ease::Linear)
        .unwrap()
        .apply(arena)
        .unwrap();
    sample.pose = figure::preset(1);
    sample.place = Placement {
        position: [0.09, 0.04, 0.12],
        turn: [6., 0., -3.],
        scale: 0.92,
    };
    let mut edit = keys::key(arena, actor, time(8), &sample, Ease::Linear).unwrap();
    edit.apply(arena).unwrap();
    edit
}

// Compute the expected elbow and wrist independently of the shot
// renderer, without the World Space member's additional transform.
fn arm(arena: &Arena, actor: EntityId, sample: &keys::Sample) -> ([f32; 3], [f32; 3]) {
    let model = figure::of_layer(arena, actor).unwrap();
    let mut body = figure::Body::of(arena.get_by_id(model).unwrap());
    body.place = sample.place;
    let rig = figure::solve(&sample.pose, &body);
    let wrist = rig[WRIST].0;
    let elbow = rig[WRIST - 1].0;
    ([0, 1, 2].map(|i| (elbow[i] + wrist[i]) * 0.5), wrist)
}

fn scrub(arena: &Arena, picture: EntityId, screen: &mut Compositor, view: &FrameView) -> Vec<u8> {
    let export =
        composite::flatten_view(arena, picture, RenderOptions::default(), Some(view)).unwrap();
    let pixels = export.bytes().unwrap();
    screen.set_view(Some(view.clone()));
    screen.sync(arena);
    // The screen draws checkerboard behind transparency. Compare to a
    // cold screen, and to every opaque pixel of the independent export.
    let mut fresh = Compositor::new(picture);
    fresh.set_view(Some(view.clone()));
    fresh.sync(arena);
    let shown = screen.display().0;
    assert!(shown == fresh.display().0);
    assert_eq!(shown.len(), pixels.len());
    assert!(
        shown
            .as_chunks::<4>()
            .0
            .iter()
            .zip(pixels.as_chunks::<4>().0)
            .all(|(a, b)| b[3] < 255 || a == b)
    );
    assert!(!screen.sync(arena));
    pixels.to_vec()
}

#[test]
fn lighting_scrubs_at_sixty_while_a_twelve_fps_actor_holds_under_a_world_lens() {
    let (mut arena, picture, actor) = scene();
    anim::edit_timeline(&arena, picture, 60, 60)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let (camera, _) = attach(&mut arena, picture, actor);
    let _ = reach(&mut arena, actor);
    let seq = anim::timeline(&arena, picture).unwrap();
    let row = setup::track_of_layer(seq, actor).unwrap();
    let request = anim::cadence::Request {
        tracks: vec![row],
        frames: 0..60,
        drawings: None,
        motion: Some(12),
        respace: false,
    };
    anim::cadence::plan(&arena, picture, &request)
        .unwrap()
        .edit
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let at = |n| Time::from_frames(n, Rate::FPS_60);
    let still = View3D::of(arena.get_by_id(actor).unwrap());
    let dark = View3D {
        intensity: 0.,
        ambient: 0.,
        light: -60.,
        fog: 0.55,
        fog_height: 0.9,
        ..still
    };
    assert!(motion::light::key(&arena, camera, at(4), &dark, Ease::Linear).is_err());
    let mut lock = doc::set(camera, sue_model::picture::LOCKED, true);
    lock.apply(&mut arena).unwrap();
    assert!(motion::light::key(&arena, actor, at(4), &dark, Ease::Linear).is_err());
    lock.revert(&mut arena).unwrap();
    let mut edit = motion::light::key(&arena, actor, at(4), &dark, Ease::Linear).unwrap();
    edit.apply(&mut arena).unwrap();
    let a = frame(&arena, picture, 0);
    let b = frame(&arena, picture, 2);
    let c = frame(&arena, picture, 4);
    assert!(a.figure(actor).is_some());
    assert_eq!(a.figure(actor), c.figure(actor));
    assert_ne!(a.figure(actor), frame(&arena, picture, 5).figure(actor));
    assert_ne!(a.view_3d(actor), b.view_3d(actor));
    assert_eq!(c.view_3d(actor), Some(dark));
    assert_eq!(a.view_3d(camera), c.view_3d(camera));
    let mut screen = Compositor::new(picture);
    let start = scrub(&arena, picture, &mut screen, &a);
    let mid = scrub(&arena, picture, &mut screen, &b);
    let end = scrub(&arena, picture, &mut screen, &c);
    assert!(start != mid && mid != end && start != end);
    assert!(mid == scrub(&arena, picture, &mut screen, &b));
    edit.revert(&mut arena).unwrap();
    assert!(start == scrub(&arena, picture, &mut screen, &frame(&arena, picture, 4)));
    edit.apply(&mut arena).unwrap();
    let lens = View3D {
        yaw: world::home().yaw + 24.,
        ..world::home()
    };
    motion::key_camera(&arena, camera, at(4), &lens, Ease::Linear)
        .apply(&mut arena)
        .unwrap();
    let moving = frame(&arena, picture, 2);
    assert_eq!(moving.view_3d(actor), b.view_3d(actor));
    assert_eq!(moving.figure(actor), a.figure(actor));
    assert_eq!(
        moving.view_3d(camera),
        motion::camera_at(&arena, camera, at(2))
    );
    assert!(mid != scrub(&arena, picture, &mut screen, &moving));
}

#[test]
fn pose_only_scrub_matches_a_baked_still_and_layered_export_through_undo() {
    let (mut arena, picture, actor) = scene();
    let mut edit = reach(&mut arena, actor);
    let model = figure::of_layer(&arena, actor).unwrap();
    let mut screen = Compositor::new(picture);
    let revision = arena.revision();
    let start = scrub(&arena, picture, &mut screen, &frame(&arena, picture, 0));
    let middle = scrub(&arena, picture, &mut screen, &frame(&arena, picture, 4));
    let end = frame(&arena, picture, 8);
    assert!(end.view_3d(actor).is_none());
    let last = scrub(&arena, picture, &mut screen, &end);
    assert!(start != middle && middle != last && start != last);
    let sample = end.figure(actor).unwrap();
    let (mut baked, page, still) = scene();
    for mut change in sample.place.edits(figure::of_layer(&baked, still).unwrap()) {
        change.apply(&mut baked).unwrap();
    }
    figure::set_pose(&baked, still, &sample.pose, "Bake")
        .unwrap()
        .apply(&mut baked)
        .unwrap();
    let expected = composite::flatten(&baked, page, RenderOptions::default()).unwrap();
    assert!(last == expected.bytes().unwrap());
    let mut poster = vec![0; last.len()];
    end.poster_planes(&arena, picture, actor, &mut poster, None)
        .unwrap();
    assert!(poster == last);
    assert_eq!(revision, arena.revision());

    edit.revert(&mut arena).unwrap();
    assert!(scrub(&arena, picture, &mut screen, &frame(&arena, picture, 8)) == start);
    edit.apply(&mut arena).unwrap();
    assert!(scrub(&arena, picture, &mut screen, &frame(&arena, picture, 8)) == last);
    // The model is a dependency even without a keyed camera.
    doc::set(model, figure::HEIGHT, 152.0)
        .apply(&mut arena)
        .unwrap();
    assert!(screen.artwork_changed(&arena));
    assert!(screen.sync(&arena));
}

#[test]
fn isolated_pick_follows_both_the_reaching_arm_and_the_camera() {
    let (mut arena, picture, actor) = scene();
    let _ = reach(&mut arena, actor);
    let model = figure::of_layer(&arena, actor).unwrap();
    let bounds = figure::Body::of(arena.get_by_id(model).unwrap()).frame();
    let base = View3D::of(arena.get_by_id(actor).unwrap());
    let other = View3D {
        yaw: -15.,
        pitch: 0.,
        ..base
    };
    for lens in [None, Some(other)] {
        if let Some(view) = lens {
            motion::key_camera(&arena, actor, time(8), &view, Ease::Linear)
                .apply(&mut arena)
                .unwrap();
        }
        let end = frame(&arena, picture, 8);
        let sample = end.figure(actor).unwrap();
        let (forearm, _) = arm(&arena, actor, sample);
        let camera = Camera::new(&lens.unwrap_or(base), SIZE, bounds);
        let pixel = camera.project(forearm).unwrap();
        assert!(Grab::at(&arena, &[actor], pixel).is_none());
        let [x, y] = pixel.map(|v| v as u32);
        let shown = composite::painted_in(
            &arena,
            picture,
            [x, y, x + 1, y + 1],
            RenderOptions::default(),
            Some(&end),
        );
        assert!(shown.contains(&actor));
        let grab = Grab::at_time(&arena, &[actor], pixel, Some(time(8))).unwrap();
        assert_eq!(grab.original(), sample.place);
    }
}

fn attach(arena: &mut Arena, picture: EntityId, actor: EntityId) -> (EntityId, EntityId) {
    let (mut make, camera) = world::create(arena, picture, None).unwrap();
    make.apply(arena).unwrap();
    world::attach(arena, picture, camera, actor)
        .unwrap()
        .apply(arena)
        .unwrap();
    let at = Placement {
        position: [-0.12, -0.85, 0.],
        turn: [-9., 0., 0.],
        scale: 0.95,
    };
    world::place(arena, camera, actor, &at)
        .unwrap()
        .apply(arena)
        .unwrap();
    let (mut make, prop) = world::add_plane(arena, picture, camera).unwrap();
    make.apply(arena).unwrap();
    let bytes = doc::raster_mut(arena, prop).unwrap().bytes_mut().unwrap();
    let [w, h] = SIZE.map(|n| n as usize);
    for y in h / 2 - 4..h / 2 + 4 {
        let center = y * w + w / 2;
        bytes.as_chunks_mut::<4>().0[center - 4..center + 4].fill([255, 0, 77, 255]);
    }
    world::set_plane_facing(arena, camera, prop, Some(true))
        .unwrap()
        .apply(arena)
        .unwrap();
    let wrist = world::Parent {
        member: actor,
        joint: Some(WRIST),
    };
    world::snap(arena, camera, prop, wrist, None)
        .unwrap()
        .apply(arena)
        .unwrap();
    (camera, prop)
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!(
        a.into_iter().zip(b).all(|(x, y)| (x - y).abs() < 0.0002),
        "{a:?} vs {b:?}"
    );
}

#[test]
fn a_hidden_actor_drives_a_visible_pickable_prop_with_a_fixed_camera() {
    let (mut arena, picture, actor) = scene();
    let (camera, prop) = attach(&mut arena, picture, actor);
    let mut edit = reach(&mut arena, actor);
    let mut hide = doc::set(actor, sue_model::picture::VISIBLE, false);
    hide.apply(&mut arena).unwrap();
    let wrist = world::parent(&arena, prop).unwrap();
    let member = Placement::of(arena.get_by_id(actor).unwrap());
    let home = world::home();
    let lens = Camera::new(&home, SIZE, FRAME);
    let mut screen = Compositor::new(picture);
    let hidden = |arena: &Arena, number| frame(arena, picture, number).hiding([actor]);
    let first = scrub(&arena, picture, &mut screen, &hidden(&arena, 0));
    let mut previous = first.clone();
    for number in [4, 8, 4, 0] {
        let view = hidden(&arena, number);
        let sample = view.figure(actor).unwrap();
        let (_, hand) = arm(&arena, actor, sample);
        let expected = member.apply(hand);
        let anchor = world::socket(&arena, camera, wrist, Some(&view)).unwrap();
        close(anchor.position, expected);
        assert!((anchor.scale - member.scale * sample.place.scale).abs() < 0.0002);
        let at = world::resolved(&arena, camera, prop, Some(&view)).unwrap();
        close(at.position, expected);
        let gesture = world::placement_frame(&arena, camera, prop, Some(&view)).unwrap();
        assert_eq!(gesture.to_local(at), Some(gesture.local));
        let mut dragged = at;
        dragged.position[0] += 0.19;
        let mut preview = view.clone();
        preview.world_place = Some((prop, gesture.to_local(dragged).unwrap()));
        let moved = world::resolved(&arena, camera, prop, Some(&preview)).unwrap();
        close(moved.position, dragged.position);
        let pixel = lens.project(expected).unwrap();
        let hit = pick(&arena, picture, camera, &home, pixel, Some(&view), true).unwrap();
        assert_eq!(hit.id, prop);
        assert!(!hit.blank);
        let pixels = scrub(&arena, picture, &mut screen, &view);
        assert!(pixels != previous);
        previous = pixels;
    }
    assert!(previous == first);
    assert!(scrub(&arena, picture, &mut screen, &frame(&arena, picture, 8)) != first);
    hide.revert(&mut arena).unwrap();
    edit.revert(&mut arena).unwrap();
    assert!(scrub(&arena, picture, &mut screen, &hidden(&arena, 8)) == first);
}

#[test]
fn world_mesh_and_wrist_use_the_same_preview_overrides_once() {
    let (mut arena, picture, actor) = scene();
    let (camera, prop) = attach(&mut arena, picture, actor);
    let _ = reach(&mut arena, actor);
    let mut view = frame(&arena, picture, 0).hiding([prop]);
    let member = Placement {
        position: [0.13, -0.73, -0.12],
        turn: [-5., 8., 0.],
        scale: 1.14,
    };
    view.world_place = Some((actor, member));
    let lens = View3D {
        yaw: -12.,
        pitch: 4.,
        ..world::home()
    };
    view.views_3d.push((camera, lens));
    let mut screen = Compositor::new(picture);
    let before = scrub(&arena, picture, &mut screen, &view);
    let sample = keys::sample(&arena, actor, time(8)).unwrap();
    let (forearm, hand) = arm(&arena, actor, &sample);
    view.figures.push((actor, sample));
    let pixel = Camera::new(&lens, SIZE, FRAME)
        .project(member.apply(forearm))
        .unwrap();
    let hit = pick(&arena, picture, camera, &lens, pixel, Some(&view), true).unwrap();
    assert_eq!(hit.id, actor);
    assert!(!hit.blank);
    let wrist = world::resolved(&arena, camera, prop, Some(&view)).unwrap();
    close(wrist.position, member.apply(hand));
    let result = scrub(&arena, picture, &mut screen, &view);
    assert!(before != result);
    let [x, y] = pixel.map(|n| n as usize);
    assert!(result[(y * SIZE[0] as usize + x) * 4 + 3] > 0);
}
