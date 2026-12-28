//! The camera curves on a 3D layer use its existing view property names.
//! The lighting curves are sampled independently in the light module.

use super::{Ease, Edit, KEYFRAMES, graph, keyframes_on};
use crate::three::{self, DISTANCE, FOV, MANGA, PAN_X, PAN_Y, PITCH, View3D, YAW};
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Time};
use sue_model::Animation;

pub(super) const CHANNELS: [&str; 8] = [
    YAW,
    PITCH,
    PAN_X,
    PAN_Y,
    DISTANCE,
    FOV,
    MANGA,
    three::TRAVEL,
];
type Values = [(&'static str, f64); CHANNELS.len()];

fn fields(view: View3D) -> [f32; CHANNELS.len()] {
    let [x, y] = view.pan;
    [
        view.yaw,
        view.pitch,
        x,
        y,
        view.distance,
        view.fov,
        view.manga,
        view.travel,
    ]
}

// Match View3D::of, including when smooth handles overshoot the keys.
// Yaw stays unwrapped so a shot can include several complete turns.
fn bounded(mut view: View3D) -> Option<View3D> {
    if !fields(view).into_iter().all(f32::is_finite) {
        return None;
    }
    view.pitch = view.pitch.clamp(-89.0, 89.0);
    view.distance = view.distance.max(0.5);
    view.fov = view.fov.clamp(5.0, 150.0);
    view.manga = view.manga.clamp(0.0, 1.0);
    view.travel = view.travel.clamp(-500., 500.);
    Some(view)
}

fn values(view: View3D) -> Option<Values> {
    let fields = fields(bounded(view)?);
    Some(std::array::from_fn(|i| (CHANNELS[i], f64::from(fields[i]))))
}

/// The animated view at this frame. A 2D transform by itself, disabled
/// keyframes or empty camera curves leave the layer's stored raster in use.
#[must_use]
pub fn camera_at(arena: &Arena, layer: EntityId, time: Time) -> Option<View3D> {
    let entity = arena.get_by_id(layer).ok()?;
    if entity.class() != three::CLASS || !keyframes_on(entity) {
        return None;
    }
    let animation = entity.ext::<Animation>()?;
    let samples = CHANNELS.map(|name| {
        let value = animation.channel(name)?.sample(time)? as f32;
        value.is_finite().then_some(value)
    });
    if samples.iter().all(Option::is_none) {
        return None;
    }
    let [yaw, pitch, x, y, distance, fov, manga, travel] = samples;
    let base = View3D::of(entity);
    bounded(View3D {
        yaw: yaw.unwrap_or(base.yaw),
        pitch: pitch.unwrap_or(base.pitch),
        pan: [x.unwrap_or(base.pan[0]), y.unwrap_or(base.pan[1])],
        distance: distance.unwrap_or(base.distance),
        fov: fov.unwrap_or(base.fov),
        manga: manga.unwrap_or(base.manga),
        travel: travel.unwrap_or(base.travel),
        ..base
    })
}

pub(super) fn current_values(arena: &Arena, layer: EntityId, time: Time) -> Option<Values> {
    let entity = arena.get_by_id(layer).ok()?;
    if entity.class() != three::CLASS {
        return None;
    }
    values(camera_at(arena, layer, time).unwrap_or_else(|| View3D::of(entity)))
}

/// Key a 3D camera gesture without changing the layer's 2D transform.
/// A first gesture after frame zero also records the original camera at
/// zero, so moving the camera leaves the start of the shot in place.
#[must_use]
pub fn key_camera(arena: &Arena, layer: EntityId, time: Time, view: &View3D, ease: Ease) -> Edit {
    let label = tr!("add-keyframe");
    let Ok(entity) = arena.get_by_id(layer) else {
        return Edit::new(label);
    };
    let mut tracks = graph::Tracks::new(arena, layer);
    if !write(&mut tracks, entity, time, view, ease) {
        return Edit::new(label);
    }
    let mut edit = tracks.finish(arena, layer, label);
    if !keyframes_on(entity) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    edit
}

// A single gesture can change lens and light together. Stage both on
// one Animation so one SetExtension cannot overwrite the other.
pub(super) fn write(
    tracks: &mut graph::Tracks,
    entity: &sue_core::Entity,
    time: Time,
    view: &View3D,
    ease: Ease,
) -> bool {
    let Some(target) = values(*view) else {
        return false;
    };
    if entity.class() != three::CLASS {
        return false;
    }
    // The graph may already contain a key on only one axis.
    let start = if time > Time::ZERO {
        values(View3D::of(entity))
    } else {
        None
    };
    for (i, (name, value)) in target.into_iter().enumerate() {
        if name == three::TRAVEL && !three::world::is_camera(entity) {
            continue;
        }
        tracks.update(name, |data| {
            if data.curve.keys().is_empty()
                && let Some(start) = &start
            {
                data.put(Time::ZERO, start[i].1, ease);
            }
            let interpolation = data
                .curve
                .keys()
                .iter()
                .find(|key| key.time == time)
                .map_or(ease, |key| Ease::of(key.interpolation));
            data.put(time, value, interpolation);
            true
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::editing::{Selection, range};
    use crate::anim::{motion, setup, timeline};
    use crate::doc;
    use sue_core::{Entity, Rate, ReversibleTransaction, SueFile};

    fn at(frame: i64) -> Time {
        Time::from_frames(frame, Rate::new(12, 1))
    }

    fn scene() -> (Arena, EntityId, EntityId, EntityId) {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 32,
            height: 32,
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let raster = doc::layers(&arena, picture).last().unwrap().id;
        let cube = Entity::empty("Cube", sue_model::class::MODEL).with_ext(three::shape(0));
        let (mut add, layer) = three::new_layer(&arena, picture, None, "Cube", cube).unwrap();
        add.apply(&mut arena).unwrap();
        (arena, picture, layer, raster)
    }

    #[test]
    fn a_camera_edit_preserves_an_existing_hold_across_the_half_turn() {
        let (mut arena, _, layer, _) = scene();
        let mut view = View3D {
            yaw: 179.,
            ..View3D::default()
        };
        for (frame, yaw, ease) in [
            (0, 179., Ease::Hold),
            (10, 202., Ease::Linear),
            (0, 181., Ease::Smooth),
        ] {
            view.yaw = yaw;
            key_camera(&arena, layer, at(frame), &view, ease)
                .apply(&mut arena)
                .unwrap();
        }
        let mut transform = motion::Pose::still([32, 32]);
        transform.position[0] = 10.;
        motion::key_transform(&arena, layer, at(5), &transform, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        assert_eq!(
            arena
                .get_by_id(layer)
                .unwrap()
                .ext::<Animation>()
                .unwrap()
                .channel(YAW)
                .unwrap()
                .keys()
                .len(),
            2
        );
        assert_eq!(camera_at(&arena, layer, at(5)).unwrap().yaw, 181.);
        assert_eq!(camera_at(&arena, layer, at(7)).unwrap().yaw, 181.);
        assert_eq!(camera_at(&arena, layer, at(10)).unwrap().yaw, 202.);
    }

    #[test]
    fn a_first_gesture_keeps_the_start_and_other_layer_curves() {
        let (mut arena, _, layer, _) = scene();
        let base = View3D::of(arena.get_by_id(layer).unwrap());
        motion::key(
            &arena,
            layer,
            at(4),
            &[(motion::ROTATION, 10.), ("other", 8.)],
            Ease::Hold,
        )
        .apply(&mut arena)
        .unwrap();
        assert_eq!(camera_at(&arena, layer, at(4)), None);
        let before = arena.get_by_id(layer).unwrap().clone();
        let end = View3D {
            yaw: base.yaw + 720.,
            pitch: base.pitch - 40.,
            pan: [-2., 1.],
            distance: base.distance + 2.,
            fov: base.fov + 30.,
            manga: 0.5,
            light: 90.,
            style: 1,
            ..base
        };
        let mut gesture = key_camera(&arena, layer, at(8), &end, Ease::Linear);
        gesture.apply(&mut arena).unwrap();
        assert_eq!(camera_at(&arena, layer, at(0)), Some(base));
        assert_eq!(
            camera_at(&arena, layer, at(4)),
            Some(View3D {
                yaw: base.yaw + 360.,
                pitch: base.pitch - 20.,
                pan: [-1., 0.5],
                distance: base.distance + 1.,
                fov: base.fov + 15.,
                manga: 0.25,
                ..base
            })
        );
        assert_eq!(View3D::of(arena.get_by_id(layer).unwrap()), base);
        let after = motion::animation_of(&arena, layer);
        for (name, curve) in before.ext::<Animation>().unwrap().channels() {
            assert_eq!(after.channel(name), Some(curve));
        }
        let mut hold = motion::set_ease(&arena, layer, &[at(0)], Ease::Hold).unwrap();
        hold.apply(&mut arena).unwrap();
        assert_eq!(camera_at(&arena, layer, at(7)), Some(base));
        hold.revert(&mut arena).unwrap();
        let mut off = motion::enable_keyframes(layer, false);
        off.apply(&mut arena).unwrap();
        assert_eq!(camera_at(&arena, layer, at(8)), None);
        off.revert(&mut arena).unwrap();
        gesture.revert(&mut arena).unwrap();
        assert_eq!(arena.get_by_id(layer).unwrap(), &before);
    }

    #[test]
    fn add_keyframe_keeps_the_camera_visible_at_the_playhead_in_the_same_animation() {
        let (mut arena, _, layer, _) = scene();
        let mut pose = motion::Pose::still([32, 32]);
        pose.position = [3., 7.];
        motion::key_pose(&arena, layer, at(2), &pose, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
        let base = View3D::of(arena.get_by_id(layer).unwrap());
        assert_eq!(camera_at(&arena, layer, at(2)), Some(base));
        let end = View3D {
            yaw: base.yaw + 80.,
            ..base
        };
        key_camera(&arena, layer, at(10), &end, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        let seen = camera_at(&arena, layer, at(4)).unwrap();
        assert!((base.yaw..base.yaw + 20.).contains(&seen.yaw));
        motion::key_pose(&arena, layer, at(4), &pose, Ease::Hold)
            .apply(&mut arena)
            .unwrap();
        assert_eq!(motion::key_times(&arena, layer), [at(2), at(4), at(10)]);
        assert_eq!(camera_at(&arena, layer, at(8)), Some(seen));
        assert_eq!(motion::pose(&arena, layer, at(4), [32, 32]), Some(pose));
        assert_eq!(
            motion::copy_keys(&arena, layer, Rate::new(12, 1), 4, 5).len(),
            13
        );
        let mut file = SueFile::new();
        file.set_arena(&arena);
        let loaded = SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(camera_at(&loaded, layer, at(8)), Some(seen));
    }

    #[test]
    fn camera_only_keys_move_copy_and_delete_on_the_layer_track() {
        use range::Operation;
        let (mut arena, picture, layer, raster) = scene();
        setup::create_timeline(&arena, picture, 12, 24, &setup::Settings::named("Shot"))
            .apply(&mut arena)
            .unwrap();
        let seq = timeline(&arena, picture).unwrap();
        let row = setup::track_of_layer(seq, layer).unwrap();
        let flat = setup::track_of_layer(seq, raster).unwrap();
        let selection = Selection::dragged(vec![row], 0, 8);
        let wrong = Selection::dragged(vec![flat], 0, 8);
        let end = View3D {
            yaw: 90.,
            ..View3D::default()
        };
        key_camera(&arena, layer, at(8), &end, Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        let frames = range::copy(&arena, picture, &selection).unwrap();
        assert!(!frames.is_empty());
        assert!(range::change(&arena, picture, &wrong, Operation::Paste(0, &frames)).is_err());
        range::change(&arena, picture, &selection, Operation::Move(10))
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(motion::key_times(&arena, layer), [at(10), at(18)]);
        assert_eq!(camera_at(&arena, layer, at(18)), Some(end));
        range::change(&arena, picture, &selection, Operation::Paste(0, &frames))
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        assert_eq!(
            camera_at(&arena, layer, at(4)),
            camera_at(&arena, layer, at(14))
        );
        let all = Selection::dragged(vec![row], 0, 18);
        let mut delete = range::change(&arena, picture, &all, Operation::Delete)
            .unwrap()
            .unwrap();
        delete.apply(&mut arena).unwrap();
        assert_eq!(camera_at(&arena, layer, at(8)), None);
        delete.revert(&mut arena).unwrap();
        assert_eq!(
            motion::key_times(&arena, layer),
            [at(0), at(8), at(10), at(18)]
        );
    }

    #[test]
    fn partial_camera_curve_does_not_pull_later_framing_into_the_start() {
        let (mut arena, _, layer, _) = scene();
        let base = View3D::of(arena.get_by_id(layer).unwrap());
        motion::key(&arena, layer, at(0), &[(three::YAW, 24.)], Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
        let end = View3D {
            yaw: 90.,
            pan: [2., -1.],
            distance: 4.,
            ..base
        };
        key_camera(&arena, layer, at(8), &end, Ease::Smooth)
            .apply(&mut arena)
            .unwrap();
        let start = camera_at(&arena, layer, at(0)).unwrap();
        assert_eq!(start.pan, base.pan);
        assert_eq!(start.distance, base.distance);
        assert_eq!(start.yaw, 24.);
        assert_eq!(camera_at(&arena, layer, at(8)), Some(end));
    }

    #[test]
    fn partial_camera_keys_keep_static_fields_and_limit_invalid_samples() {
        let (mut arena, _, layer, raster) = scene();
        let base = View3D::of(arena.get_by_id(layer).unwrap());
        assert!(key_camera(&arena, raster, at(0), &base, Ease::Smooth).is_empty());
        let invalid = View3D {
            yaw: f32::NAN,
            ..base
        };
        assert!(key_camera(&arena, layer, at(0), &invalid, Ease::Smooth).is_empty());
        let keys = [
            (PITCH, -120.),
            (DISTANCE, -1.),
            (FOV, 160.),
            (MANGA, 4.),
            (PAN_X, f64::MAX),
        ];
        for id in [raster, layer] {
            motion::key(&arena, id, at(0), &keys, Ease::Hold)
                .apply(&mut arena)
                .unwrap();
        }
        assert_eq!(camera_at(&arena, raster, at(0)), None);
        assert_eq!(
            camera_at(&arena, layer, at(0)),
            Some(View3D {
                pitch: -89.,
                distance: 0.5,
                fov: 150.,
                manga: 1.,
                ..base
            })
        );
    }
}
