use super::{Edit, View3D, capture, target};
use crate::anim::{self, motion, motion::graph, setup};
use std::collections::BTreeSet;
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Time};
use sue_model::{Animation, Curve, Interpolation, Key};

/// Sorted distinct camera key times. Layer, opacity and pose keys do not
/// make extra stops. Disabled camera keys remain available for navigation.
#[must_use]
pub fn key_times(arena: &Arena, camera: EntityId) -> Vec<Time> {
    let Some(animation) = arena
        .get_by_id(camera)
        .ok()
        .filter(|e| super::super::is_camera(e))
        .and_then(|e| e.ext::<Animation>())
    else {
        return Vec::new();
    };
    let mut times: Vec<_> = graph::CAMERA_CHANNELS
        .into_iter()
        .filter_map(|name| animation.channel(name))
        .flat_map(|curve| curve.keys().iter().map(|key| key.time))
        .collect();
    times.sort_unstable();
    times.dedup();
    times
}

/// Hold a new camera at the playhead until the next key in each channel.
/// A moving shot gets a final sample one frame before the cut. A static
/// shot only needs its original hold. Keep unrelated layer curves intact.
pub fn cut(arena: &Arena, camera: EntityId, time: Time, view: &View3D) -> Result<Edit, String> {
    let picture = target(arena, camera)?;
    let sequence =
        anim::timeline(arena, picture).ok_or_else(|| tr!("this-canvas-has-no-timeline"))?;
    let rate = sequence.rate;
    // At uncommon rates a rounded frame boundary can fall a flick before
    // its nominal frame. Require an actual timeline frame either way.
    let mut frame = time.frame(rate);
    if Time::from_frames(frame, rate) < time {
        frame = frame.saturating_add(1);
    }
    if frame < 0
        || frame >= i64::from(anim::length(arena, picture))
        || Time::from_frames(frame, rate) != time
    {
        return Err(tr!("world-shot-frame"));
    }
    let entity = arena
        .get_by_id(camera)
        .map_err(|_| tr!("world-model-pick"))?;
    if entity
        .property(motion::KEYFRAMES)
        .is_some_and(|v| v.as_bool().is_none())
    {
        return Err(tr!("world-shot-invalid"));
    }
    if !motion::keyframes_on(entity)
        && entity
            .ext::<Animation>()
            .is_some_and(|a| a.channels().any(|(_, curve)| !curve.keys().is_empty()))
    {
        // Turning keyframes back on would also reveal dormant layer motion.
        return Err(tr!("world-shot-disabled"));
    }
    let base = capture(&View3D::of(entity))?;
    let new = capture(view)?;
    let previous = (frame > 0).then(|| Time::from_frames(frame - 1, rate));
    let mut edit =
        graph::camera_segments(arena, camera, tr!("world-shot-cut"), |i, curve, manual| {
            if !curve.keys().iter().all(valid_key) {
                return false;
            }
            if let Some(before) = previous
                && !preserve(curve, manual, time, before, base[i].into())
            {
                return false;
            }
            hold(curve, manual, time, new[i].into());
            true
        })
        .ok_or_else(|| tr!("world-shot-invalid"))?;
    if !motion::keyframes_on(entity) {
        edit = edit.then(SetProperty::new(camera, motion::KEYFRAMES, true));
    }
    Ok(setup::with_layer_track(arena, picture, camera, edit))
}

fn valid_key(key: &Key) -> bool {
    (key.value as f32).is_finite()
        && match key.interpolation {
            Interpolation::Bezier { out, incoming } => {
                out.into_iter().chain(incoming).all(f64::is_finite)
            }
            _ => true,
        }
}

fn hold(curve: &mut Curve, manual: &mut BTreeSet<Time>, time: Time, value: f64) {
    manual.remove(&time);
    curve.insert(Key {
        time,
        value,
        interpolation: Interpolation::Constant,
    });
}

fn preserve(
    curve: &mut Curve,
    manual: &mut BTreeSet<Time>,
    time: Time,
    before: Time,
    base: f64,
) -> bool {
    let keys = curve.keys();
    let index = keys.partition_point(|key| key.time < time);
    if index == 0 {
        // Before a channel's first key it displays that key's value.
        let start = keys.first().map_or(base, |key| key.value);
        hold(curve, manual, Time::ZERO, start);
        return true;
    }
    let mut left = keys[index - 1];
    if left.interpolation == Interpolation::Constant {
        return true;
    }
    if left.time >= before || index == keys.len() {
        // This key already closes the shot, or was held past its end.
        hold(curve, manual, left.time, left.value);
        return true;
    }
    let Some(value) = curve.sample(before).filter(|v| (*v as f32).is_finite()) else {
        return false;
    };
    if let Interpolation::Bezier { out, incoming } = left.interpolation {
        left.interpolation = prefix(left, keys[index], before, value, out, incoming);
        if !valid_key(&left) {
            return false;
        }
        // The split segment has deliberate handles, even when its parent
        // used automatic smoothing. Keep them through future key edits.
        manual.insert(left.time);
        curve.insert(left);
    }
    hold(curve, manual, before, value);
    true
}

/// Split the original Bezier at the last pre-cut sample. Solve its time
/// coordinate like Curve::sample, then keep the left de Casteljau polygon.
/// Simply moving the old end key would retime the entire camera move.
fn prefix(
    left: Key,
    right: Key,
    before: Time,
    value: f64,
    out: [f64; 2],
    incoming: [f64; 2],
) -> Interpolation {
    let span = (right.time - left.time).seconds();
    let x = (before - left.time).seconds();
    let x1 = out[0].clamp(0., span);
    let x2 = (span + incoming[0]).clamp(0., span);
    let (mut low, mut high) = (0., 1.);
    for _ in 0..48 {
        let t = (low + high) * 0.5;
        let u = 1. - t;
        if 3. * u * u * t * x1 + 3. * u * t * t * x2 + t * t * t * span < x {
            low = t;
        } else {
            high = t;
        }
    }
    let t = (low + high) * 0.5;
    let u = 1. - t;
    let y1 = left.value + out[1];
    let y2 = right.value + incoming[1];
    Interpolation::Bezier {
        out: [t * x1, t * out[1]],
        incoming: [
            2. * u * t * x1 + t * t * x2 - x,
            u * u * left.value + 2. * u * t * y1 + t * t * y2 - value,
        ],
    }
}
