//! A small layered portrait exercises Sue's own document, history, layer
//! visibility, player bindings and the four PNGtuber states together.
pub(super) mod artwork;
use super::*;
use crate::doc;
use sue_core::{
    Arena, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction, UndoStack, Value,
};
use sue_model::picture;

const SIZE: [u32; 2] = [48, 52];
const SKIN: [u8; 4] = [253, 196, 164, 255];
const INK: [u8; 4] = [43, 19, 25, 255];

fn image([l, t, r, b]: [u32; 4], color: [u8; 4]) -> RasterTile2D {
    let [w, h] = SIZE;
    let mut raster = RasterTile2D::new(w, h, PixelFormat::Rgba8).unwrap();
    let bytes = raster.bytes_mut().unwrap();
    for y in t..b {
        for x in l..r {
            let i = ((y * w + x) * 4) as usize;
            bytes[i..i + 4].copy_from_slice(&color);
        }
    }
    raster
}

pub(super) fn portrait() -> (Arena, EntityId, Vec<EntityId>) {
    let mut arena = Arena::new();
    let drawings = [
        ("Back hair", [4, 3, 42, 49], [123, 29, 64, 255]),
        ("Neck", [16, 26, 31, 52], SKIN),
        ("Face", [6, 5, 42, 40], SKIN),
        ("Eye L", [10, 15, 20, 25], [255; 4]),
        ("Iris L", [13, 17, 18, 24], [10, 97, 168, 255]),
        ("Lashes L", [9, 14, 20, 16], INK),
        ("Blink L", [9, 20, 20, 22], INK),
        ("Mouth closed", [19, 30, 29, 32], INK),
        ("Mouth open", [18, 29, 30, 37], [136, 42, 79, 255]),
        ("Mouth smile", [19, 31, 29, 34], [238, 66, 79, 255]),
        ("Sketch", [10, 10, 14, 12], [255, 0, 0, 255]),
        ("Empty", [0, 0, 0, 0], INK),
    ];
    let (mut edit, page) = doc::create_with_layers(
        &doc::NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            paper: None,
            ..Default::default()
        },
        drawings
            .into_iter()
            .map(|(n, r, c)| (n.into(), image(r, c)))
            .collect(),
    )
    .unwrap();
    edit.apply(&mut arena).unwrap();
    let ids: Vec<_> = doc::layers(&arena, page)
        .iter()
        .map(|info| info.id)
        .collect();
    for i in [6, 8, 9, 10] {
        doc::set(ids[i], picture::VISIBLE, false)
            .apply(&mut arena)
            .unwrap();
    }
    doc::set(ids[4], picture::CLIP, true)
        .apply(&mut arena)
        .unwrap();
    (arena, page, ids)
}

fn sample(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE[0] + x) * 4) as usize;
    bytes[i..i + 4].try_into().unwrap()
}

#[test]
fn player_starts_at_rest_and_four_states_keep_the_same_canvas() {
    let (a, p, ids) = portrait();
    let rig = Rig::load(&a, p).unwrap();
    assert!(!Rig::saved(&a, p));
    assert_eq!(rig.part(ids[10]).unwrap().role, Role::Ignore);
    assert_eq!(rig.part(ids[8]).unwrap().role, Role::MouthOpen);
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    assert_eq!(studio.mesh(4).unwrap().clip_to, Some(3));
    assert_eq!(studio.empty(), [ids[11]]);
    assert_eq!(studio.parts().len(), 10);
    let frame = studio.render(Pose::default(), SIZE).unwrap();
    assert_eq!(sample(&frame, 14, 20), [10, 97, 168, 255]);
    assert_eq!(sample(&frame, 23, 30), INK);
    assert_eq!(sample(&frame, 23, 44), SKIN);
    assert_eq!(sample(&frame, 23, 34), SKIN);
    let wink = studio
        .render(
            Pose::expression(Expression::Wink).with(Channel::HeadRoll, 0.),
            SIZE,
        )
        .unwrap();
    assert_eq!(sample(&wink, 14, 20), INK);
    assert_eq!(sample(&wink, 14, 17), SKIN);
    let exported = studio.export(&rig, Format::States, 0, false).unwrap();
    let files = sue_io::zip::read_zip(&exported).unwrap();
    assert_eq!(files.len(), 4);
    for ((name, bytes), state) in files.iter().zip(State::ALL) {
        assert_eq!(name, state.filename());
        let rgba = sue_io::decode_png(bytes).unwrap().tile;
        assert_eq!([rgba.width(), rgba.height()], SIZE);
        let out = rgba.bytes().unwrap();
        assert_eq!(out, studio.render(state.pose(rig.pose), SIZE).unwrap());
        assert_eq!(
            sample(out, 14, 20) == INK,
            matches!(state, State::Blink | State::TalkBlink)
        );
        assert_eq!(
            sample(out, 24, 34) != SKIN,
            matches!(state, State::Talk | State::TalkBlink)
        );
    }
    assert_eq!(
        &studio.export(&rig, Format::Inochi, 0, false).unwrap()[..8],
        b"TRNSRTS\0"
    );
    assert_eq!(
        &studio.export(&rig, Format::Cubism, 0, false).unwrap()[..4],
        b"8BPS"
    );
    let html = String::from_utf8(studio.export(&rig, Format::Browser, 0, false).unwrap()).unwrap();
    assert!(html.contains("head_yaw"));
    assert!(html.contains("avatar"));
    let mini = studio.export(&rig, Format::Mini, 128, false).unwrap();
    assert!(mini.windows(4).any(|v| v == b"AIMG"));
    assert!(!Rig::saved(&a, p));
    assert!(!doc::layers(&a, p)[8].style.visible);
}

#[test]
fn keeping_the_rig_saves_only_metadata_and_undo_restores_the_source() {
    let (mut a, p, ids) = portrait();
    let before = doc::layers(&a, p);
    let mut rig = Rig::suggest(&a, p);
    let point = Pin {
        position: [0.3, 0.4],
        shift: [-0.05, 0.03],
        radius: 0.16,
    };
    let mut key = Keyform::new(Channel::HeadYaw, 4);
    key.pins.push(point);
    key.shift = [0.2, 0.1];
    key.scale = [1.2, 0.7];
    key.angle = 11.;
    key.opacity = Some(0.7);
    let part = rig.part_mut(ids[3]).unwrap();
    part.grid = 12;
    part.strength = 1.2;
    part.pivot = Some([0.25, 0.3]);
    part.set_form(key).unwrap();
    rig.pose = Pose::expression(Expression::Smile);
    rig.head = Some([0.04, 0.1, 0.92, 0.8]);
    rig.sort = true;
    rig.expressions.push(("Ready".into(), rig.pose));
    let mut undo = UndoStack::new();
    let change = rig.edit(&a, p).unwrap().unwrap();
    undo.apply(&mut a, change).unwrap();
    assert_eq!(Rig::load(&a, p).unwrap(), rig);
    assert!(rig.edit(&a, p).unwrap().is_none());
    assert_eq!(doc::layers(&a, p), before);
    undo.undo(&mut a).unwrap();
    assert!(!Rig::saved(&a, p));
    undo.redo(&mut a).unwrap();
    assert_eq!(Rig::load(&a, p).unwrap(), rig);
    let (mut add, layer) = doc::add_raster_layer(&a, p, Some(ids[4]), "Bang".into(), None).unwrap();
    add.apply(&mut a).unwrap();
    assert_eq!(
        Rig::load(&a, p).unwrap().part(layer).unwrap().role,
        Role::Ignore
    );
    assert!(rig.edit(&a, p).is_err());
}

#[test]
fn keyforms_are_local_to_the_selected_stop_and_interpolate() {
    let (a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    let part = rig.part_mut(ids[1]).unwrap();
    part.strength = 0.;
    let mut key = Keyform::new(Channel::GazeX, 2);
    key.shift = [0.25, 0.];
    key.opacity = Some(0.5);
    part.set_form(key).unwrap();
    assert!(studio.rebind(&a, p, &rig));
    let (neutral, alpha) = studio.posed(1, Pose::default()).unwrap();
    assert_eq!(alpha, 1.);
    for (v, motion) in [(-1., 0.), (0.5, 6.), (1., 12.)] {
        let (vertices, opacity) = studio
            .posed(1, Pose::default().with(Channel::GazeX, v))
            .unwrap();
        assert!((opacity - (1. - motion / 24.)).abs() < 0.00001);
        for (a, b) in neutral.iter().zip(vertices) {
            assert!((b[0] - a[0] - motion).abs() < 0.0001);
            assert_eq!(a[1], b[1]);
        }
    }
    let mut pin = Keyform::new(Channel::GazeX, 2);
    pin.pins.push(Pin {
        position: [0.5, 0.75],
        shift: [0., 0.08],
        radius: 0.14,
    });
    rig.part_mut(ids[1]).unwrap().set_form(pin).unwrap();
    assert!(studio.rebind(&a, p, &rig));
    let (vertices, _) = studio
        .posed(1, Pose::default().with(Channel::GazeX, 1.))
        .unwrap();
    let mesh = &studio.mesh(1).unwrap().vertices;
    assert_eq!(vertices[0], mesh[0]);
    assert!(vertices.iter().zip(mesh).any(|(v, p)| v[1] - p[1] > 3.));
}

#[test]
fn iris_mask_suggestions_respect_the_side_draw_order_and_existing_clips() {
    let (a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    assert!(studio.eye_clips(&rig).is_empty());
    rig.part_mut(ids[4]).unwrap().clip = None;
    studio = Studio::capture(&a, p, &rig).unwrap();
    assert_eq!(studio.eye_clips(&rig), vec![(ids[4], ids[3])]);
    rig.part_mut(ids[4]).unwrap().role = Role::IrisR;
    assert!(studio.eye_clips(&rig).is_empty());
    rig.part_mut(ids[4]).unwrap().role = Role::IrisL;
    rig.part_mut(ids[3]).unwrap().clip = Some(ids[2]);
    assert!(studio.eye_clips(&rig).is_empty());
    let eye = rig.part_mut(ids[3]).unwrap();
    eye.clip = None;
    rig.part_mut(ids[4]).unwrap().clip = Some(ids[3]);
    rig.parts.swap(3, 4);
    rig.sort = true;
    let order = rig.order();
    let at = order.iter().position(|b| b.layer == ids[3]).unwrap();
    assert_eq!(order[at + 1].layer, ids[4]);
}

#[test]
fn pose_cache_never_reuses_artwork_after_a_repaint() {
    let (mut a, p, ids) = portrait();
    let rig = Rig::suggest(&a, p);
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    assert!(studio.buffer_bytes() > 0);
    assert!(studio.rebind(&a, p, &rig));
    let old = studio.render(Pose::default(), SIZE).unwrap();
    doc::set(ids[2], picture::OPACITY, 0.3_f64)
        .apply(&mut a)
        .unwrap();
    assert!(!studio.rebind(&a, p, &rig));
    let fresh = Studio::capture(&a, p, &rig)
        .unwrap()
        .render(Pose::default(), SIZE)
        .unwrap();
    assert_ne!(old, fresh);
}

#[test]
fn excluded_parts_keep_their_warp_targets_when_reopened() {
    let (mut a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    let part = rig.part_mut(ids[4]).unwrap();
    part.pivot = Some([0.4, 0.5]);
    part.grid = 12;
    let mut shape = Keyform::new(Channel::HeadYaw, 4);
    shape.shift = [0.03, 0.];
    part.set_form(shape.clone()).unwrap();
    part.role = Role::Ignore;
    rig.edit(&a, p).unwrap().unwrap().apply(&mut a).unwrap();
    let mut loaded = Rig::load(&a, p).unwrap();
    assert_eq!(loaded, rig);
    let restored = loaded.part_mut(ids[4]).unwrap();
    restored.role = Role::IrisL;
    assert_eq!(restored.form(Channel::HeadYaw, 4), Some(&shape));
    assert!(Studio::capture(&a, p, &loaded).is_ok());
}

#[test]
fn zero_strength_still_swaps_art_and_a_static_mask_does_not_disable_blink() {
    let (a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    for b in &mut rig.parts {
        b.strength = 0.;
    }
    rig.part_mut(ids[4]).unwrap().clip = Some(ids[2]);
    let studio = Studio::capture(&a, p, &rig).unwrap();
    let neutral = Pose::default();
    let blink = neutral.with(Channel::BlinkL, 1.);
    let talk = neutral.with(Channel::MouthOpen, 1.);
    for (i, idle, posed, pose) in [
        (4, 1., 0., blink),
        (6, 0., 1., blink),
        (7, 1., 0., talk),
        (8, 0., 1., talk),
    ] {
        let (v, base) = studio.posed(i, neutral).unwrap();
        let (w, changed) = studio.posed(i, pose).unwrap();
        assert_eq!((base, changed), (idle, posed));
        assert_eq!(v, w);
    }
}

#[test]
fn moving_lids_leave_the_clipped_iris_round_and_exchange_ink_without_ghosts() {
    let (a, p, _) = portrait();
    let rig = Rig::suggest(&a, p);
    let studio = Studio::capture(&a, p, &rig).unwrap();
    let base = Pose::default().with(Channel::GazeX, 0.8);
    let iris = studio.posed(4, base).unwrap();
    let eye = studio.posed(3, base).unwrap();
    for percent in 0..=100 {
        let pose = base.with(Channel::BlinkL, percent as f32 / 100.);
        let current = studio.posed(3, pose).unwrap();
        let closed = percent >= 77;
        assert_eq!(current.1, if closed { 0. } else { 1. });
        assert_eq!(studio.posed(5, pose).unwrap().1, current.1);
        assert_eq!(studio.posed(6, pose).unwrap().1, 1. - current.1);
        assert_eq!(studio.posed(4, pose).unwrap(), iris);
        if percent > 0 && !closed {
            assert!(current.0[0][1] > eye.0[0][1]);
            assert!(current.0.last().unwrap()[1] < eye.0.last().unwrap()[1]);
        }
    }
}

#[test]
fn speaking_and_smiling_keep_one_inked_mouth_at_each_slider_position() {
    let (a, p, _) = portrait();
    let rig = Rig::suggest(&a, p);
    let studio = Studio::capture(&a, p, &rig).unwrap();
    for percent in 0..=100 {
        for talking in [0., 0.18, 0.19, 0.28, 0.57, 1.] {
            let pose = Pose::default()
                .with(Channel::Smile, percent as f32 / 100.)
                .with(Channel::MouthOpen, talking);
            let expected = if talking >= 0.19 {
                8
            } else if percent >= 50 {
                9
            } else {
                7
            };
            for i in 7..=9 {
                let opacity = studio.posed(i, pose).unwrap().1;
                assert_eq!(opacity, if i == expected { 1. } else { 0. });
            }
        }
    }
}

#[test]
fn moving_the_face_pivot_preserves_eye_registration_on_tilt() {
    let (a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    rig.part_mut(ids[2]).unwrap().pivot = Some([0.33, 0.71]);
    let custom = Studio::capture(&a, p, &rig).unwrap();
    rig.part_mut(ids[2]).unwrap().pivot = None;
    let original = Studio::capture(&a, p, &rig).unwrap();
    let tilt = Pose::default().with(Channel::HeadRoll, 30.);
    let delta = |i| {
        let a = custom.posed(i, tilt).unwrap().0[0];
        let b = original.posed(i, tilt).unwrap().0[0];
        [a[0] - b[0], a[1] - b[1]]
    };
    let d = delta(2);
    assert!(d[0].abs() + d[1].abs() > 0.5);
    for index in 3..10 {
        let eye = delta(index);
        for axis in 0..2 {
            assert!((eye[axis] - d[axis]).abs() < 0.0001);
        }
    }
}

#[test]
fn invalid_data_is_not_erased_and_invalid_clip_cannot_escape_the_page() {
    let (mut a, p, ids) = portrait();
    let mut rig = Rig::suggest(&a, p);
    rig.part_mut(ids[1]).unwrap().clip = Some(ids[3]);
    assert!(Studio::capture(&a, p, &rig).is_err());
    rig.part_mut(ids[1]).unwrap().clip = None;
    let mut bad = Keyform::new(Channel::BlinkL, 3);
    bad.shift[0] = f32::NAN;
    assert!(rig.part_mut(ids[6]).unwrap().set_form(bad).is_err());
    doc::set(p, picture::LOCKED, true).apply(&mut a).unwrap();
    assert!(rig.edit(&a, p).is_err());
    doc::set(p, picture::LOCKED, false).apply(&mut a).unwrap();
    doc::set(p, rig::PROPERTY, Value::List(vec![Value::Int(99)]))
        .apply(&mut a)
        .unwrap();
    assert!(Rig::load(&a, p).is_err());
    assert!(rig.edit(&a, p).is_err());
}

#[test]
fn compound_player_suffixes_are_unambiguous_and_animation_uses_one_pose_per_frame() {
    use crate::anim::motion::Ease;
    for kind in Format::ALL {
        let filename = format!("Mira.{}", kind.extension().to_uppercase());
        assert_eq!(Format::for_filename(&filename), Some(kind));
        assert_eq!(Format::named(kind.extension()), Some(kind));
    }
    for name in ["Loop", "No.ext", "itemzip", "rootveado"] {
        assert_eq!(Format::for_filename(name), None);
    }
    let (a, p, _) = portrait();
    let mut rig = Rig::load(&a, p).unwrap();
    let mut studio = Studio::capture(&a, p, &rig).unwrap();
    let smile = Pose::default().with(Channel::Smile, 1.);
    rig.take.configure(15, 9).unwrap();
    rig.take.put(1, Pose::default(), Ease::Smooth).unwrap();
    rig.take.put(6, smile, Ease::Smooth).unwrap();
    let mut stream = Item::start(&studio, &rig, Format::MiniMotion, 0).unwrap();
    assert_eq!(stream.progress(), 0.);
    let output = studio.export(&rig, Format::MiniMotion, 0, false).unwrap();
    for i in 1..36 {
        assert!(stream.advance(&studio).unwrap().is_none());
        assert!((stream.progress() - i as f32 / 36.).abs() < 1e-6);
    }
    assert_eq!(stream.advance(&studio).unwrap().unwrap(), output);
    assert_eq!(stream.progress(), 1.);
    assert!(stream.advance(&studio).is_err());
    let sidecars =
        sue_io::zip::read_zip(&studio.export(&rig, Format::CubismMotion, 0, false).unwrap())
            .unwrap();
    assert!(
        sidecars
            .iter()
            .any(|(name, _)| name.ends_with(".motion3.json"))
    );
    assert!(
        sidecars
            .iter()
            .any(|(name, _)| name.ends_with(".exp3.json"))
    );
}
