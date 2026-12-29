//! One layer's part of a frame range edit. A move computes its result
//! from the original keys, including when source and destination overlap.

use super::*;
use crate::anim::editing::Selection;
use crate::anim::editing::range::Cycle;
use graph::{Channel, Tracks};
use std::ops::Range;

/// The channels a paint timeline can actually edit on this track.
pub(in crate::anim) fn channels(arena: &Arena, layer: EntityId) -> Vec<String> {
    if crate::camera::is_camera(arena, layer) {
        crate::camera::VALUES
            .into_iter()
            .map(str::to_owned)
            .collect()
    } else {
        let mut names: Vec<_> = VALUES
            .into_iter()
            .map(str::to_owned)
            .chain(pins::channels(arena, layer))
            .chain(limb::channels(arena, layer))
            .collect();
        if crate::three::is_3d(arena, layer) {
            names.extend(camera3d::CHANNELS.map(str::to_owned));
            if crate::three::model_of(arena, layer).is_some() {
                names.extend(super::light::CHANNELS.map(str::to_owned));
            } else if crate::three::world::is_world(arena, layer) {
                names.extend(crate::three::world::lighting::CHANNELS.map(str::to_owned));
            }
            names.extend(super::figure::channels(arena, layer));
        }
        if crate::three::world::direct_owner(arena, layer).is_some() {
            names.extend(PLACEMENT_VALUES.map(str::to_owned));
        }
        names
    }
}

pub(in crate::anim) fn copy(
    arena: &Arena,
    layer: EntityId,
    rate: Rate,
    frames: Range<u32>,
) -> Vec<CopiedKey> {
    let known: std::collections::HashSet<_> = channels(arena, layer).into_iter().collect();
    let mut keys = copy_keys(arena, layer, rate, frames.start, frames.end);
    keys.retain(|key| known.contains(&key.channel));
    keys
}

pub(in crate::anim) struct Paste<'a> {
    pub at: u32,
    pub rate: Rate,
    pub keys: &'a [CopiedKey],
}

/// Remove, insert or do both in one component change. Each channel is
/// smoothed once, including a channel pasted across different frame rates.
pub(in crate::anim) fn replace(
    arena: &Arena,
    layer: EntityId,
    rate: Rate,
    remove: Option<Range<u32>>,
    paste: Option<Paste<'_>>,
    label: &str,
) -> Option<Edit> {
    let entity = arena.get_by_id(layer).ok()?;
    let mut tracks = None;
    // A pose can have hundreds of channels. Group the incoming keys once.
    let mut grouped = std::collections::HashMap::<&str, Vec<&CopiedKey>>::new();
    if let Some(data) = &paste {
        for copied in data.keys {
            grouped
                .entry(copied.channel.as_str())
                .or_default()
                .push(copied);
        }
    }
    for name in channels(arena, layer) {
        let present = entity
            .ext::<Animation>()
            .and_then(|anim| anim.channel(&name));
        let erase = remove.as_ref().is_some_and(|range| {
            present.is_some_and(|curve| {
                let start = curve.keys().partition_point(|key| {
                    crate::anim::frame_index(key.time, rate) < i64::from(range.start)
                });
                curve.keys().get(start).is_some_and(|key| {
                    crate::anim::frame_index(key.time, rate) < i64::from(range.end)
                })
            })
        });
        let inserts = grouped.get(name.as_str());
        if !erase && inserts.is_none() {
            continue;
        }
        let tracks = tracks.get_or_insert_with(|| Tracks::new(arena, layer));
        tracks.update(&name, |data| {
            if let Some(range) = remove.as_ref().filter(|_| erase) {
                let mut kept = Curve::new();
                for key in data.curve.keys() {
                    let frame = crate::anim::frame_index(key.time, rate);
                    if (i64::from(range.start)..i64::from(range.end)).contains(&frame) {
                        data.manual.remove(&key.time);
                    } else {
                        kept.insert(*key);
                    }
                }
                data.curve = kept;
            }
            if let (Some(paste), Some(inserts)) = (&paste, inserts) {
                let scale = paste.rate.as_f64() / rate.as_f64();
                for copied in inserts {
                    let time =
                        Time::from_frames(i64::from(paste.at) + i64::from(copied.offset), rate);
                    let mut interpolation = copied.interpolation;
                    if copied.manual {
                        data.manual.insert(time);
                        if let Interpolation::Bezier { out, incoming } = &mut interpolation {
                            out[0] *= scale;
                            incoming[0] *= scale;
                        }
                    } else {
                        data.manual.remove(&time);
                    }
                    data.curve.insert(Key {
                        time,
                        value: copied.value,
                        interpolation,
                    });
                }
            }
            true
        });
    }
    let mut edit = tracks?.finish(arena, layer, label.to_owned());
    if remove.is_none() && !keyframes_on(entity) && !crate::camera::is_camera(arena, layer) {
        edit = edit.then(SetProperty::new(layer, KEYFRAMES, true));
    }
    Some(edit)
}

/// Restrict a cubic to part of its time interval. Its end derivatives
/// give the exact control arms of the smaller cubic. This avoids baking
/// a key per frame when a selection starts in the middle of a tween.
fn clipped(left: Key, right: Key, from: Time, to: Time) -> Interpolation {
    let Interpolation::Bezier { out, incoming } = left.interpolation else {
        return left.interpolation;
    };
    if from == left.time && to == right.time {
        return left.interpolation;
    }
    let span = (right.time - left.time).seconds();
    let x = [
        0.0,
        out[0].clamp(0.0, span),
        (span + incoming[0]).clamp(0.0, span),
        span,
    ];
    let y = [
        left.value,
        left.value + out[1],
        right.value + incoming[1],
        right.value,
    ];
    let parameter = |time: Time| {
        if time == left.time {
            return 0.0;
        }
        if time == right.time {
            return 1.0;
        }
        let target = (time - left.time).seconds();
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..48 {
            let t = (low + high) * 0.5;
            let u = 1.0 - t;
            let at = 3.0 * u * u * t * x[1] + 3.0 * u * t * t * x[2] + t * t * t * x[3];
            if at < target { low = t } else { high = t }
        }
        (low + high) * 0.5
    };
    let a = parameter(from);
    let b = parameter(to);
    let arm = |p: [f64; 4], t: f64| {
        let u = 1.0 - t;
        (b - a) * (u * u * (p[1] - p[0]) + 2.0 * t * u * (p[2] - p[1]) + t * t * (p[3] - p[2]))
    };
    Interpolation::Bezier {
        out: [arm(x, a), arm(y, a)],
        incoming: [-arm(x, b), -arm(y, b)],
    }
}

/// A key on the original curve and the segment from it to `end`.
pub(super) fn fragment(data: &Channel, time: Time, end: Time) -> (Key, bool) {
    let keys = data.curve.keys();
    let i = keys.partition_point(|key| key.time <= time);
    let value = if i > 0 && keys[i - 1].time == time {
        keys[i - 1].value
    } else {
        data.curve.sample(time).unwrap_or(0.0)
    };
    let mut key = Key {
        time,
        value,
        interpolation: Interpolation::Constant,
    };
    if i > 0
        && time < end
        && let Some(right) = keys.get(i)
    {
        let left = keys[i - 1];
        key.interpolation = clipped(left, *right, time, end.min(right.time));
        return (key, data.manual.contains(&left.time));
    }
    (key, false)
}

pub(super) fn add(data: &mut Channel, key: Key, manual: bool) {
    data.curve.insert(key);
    if manual {
        data.manual.insert(key.time);
    } else {
        data.manual.remove(&key.time);
    }
}

fn reverse(interpolation: Interpolation) -> Interpolation {
    match interpolation {
        Interpolation::Bezier { out, incoming } => Interpolation::Bezier {
            out: [-incoming[0], incoming[1]],
            incoming: [-out[0], out[1]],
        },
        other => other,
    }
}

fn repeated(
    data: &Channel,
    rate: Rate,
    selection: &Selection,
    cycle: Cycle,
    length: u32,
) -> Channel {
    let at = |frame: u32| Time::from_frames(i64::from(frame), rate);
    let (first, last, tail) = (
        at(selection.start),
        at(selection.end - 1),
        at(selection.end),
    );
    let added = cycle.extra(selection.span());
    let stride = cycle.stride(selection.span());
    let keys = data.curve.keys();
    let mut out = Channel::default();
    for &key in keys.iter().take_while(|key| key.time < first) {
        let (key, manual) = fragment(data, key.time, first);
        add(&mut out, key, manual);
    }
    // Boundary samples are necessary even when the artist picked the
    // middle of an interpolated movement without either of its keys.
    let mut times = vec![first];
    times.extend(
        keys.iter()
            .map(|key| key.time)
            .filter(|time| first < *time && *time < last),
    );
    if first < last {
        times.push(last)
    }
    let nodes: Vec<_> = times
        .into_iter()
        .map(|time| fragment(data, time, last))
        .collect();
    for pass in 0..=cycle.copies {
        let reversed = cycle.ping_pong && !pass.is_multiple_of(2);
        let origin = at(selection.start + pass * stride);
        for i in 0..nodes.len() {
            let index = if reversed { nodes.len() - 1 - i } else { i };
            let (mut key, mut manual) = nodes[index];
            if reversed {
                key.time = origin + (last - key.time);
                if let Some(previous) = index.checked_sub(1) {
                    let (prev, was_manual) = nodes[previous];
                    key.interpolation = reverse(prev.interpolation);
                    manual = was_manual;
                    // A held step changes on the first reversed frame
                    // after the turn, not at the far end of the hold.
                    if key.interpolation == Interpolation::Constant
                        && key.value != prev.value
                        && nodes[index].0.time - prev.time > at(1)
                    {
                        add(&mut out, key, false);
                        key.time = key.time + at(1);
                        key.value = prev.value;
                    }
                } else {
                    key.interpolation = Interpolation::Constant;
                    manual = false;
                }
            } else {
                key.time = origin + (key.time - first);
            }
            add(&mut out, key, manual);
        }
    }
    // The first untouched frame follows the final pass. An explicit
    // boundary keeps an odd number of reverse passes from changing it.
    let ends_reversed = cycle.ping_pong && !cycle.copies.is_multiple_of(2);
    if !ends_reversed {
        let (mut key, manual) = fragment(data, last, keys.last().map_or(last, |key| key.time));
        if let Some(original) = keys.last().filter(|key| key.time == last) {
            key.interpolation = original.interpolation;
        }
        key.time = key.time + at(added);
        add(&mut out, key, manual);
    } else if (selection.end < length || keys.last().is_some_and(|key| key.time > tail))
        && keys.binary_search_by_key(&tail, |key| key.time).is_err()
    {
        let (mut key, manual) = fragment(data, tail, keys.last().map_or(tail, |key| key.time));
        key.time = key.time + at(added);
        add(&mut out, key, manual);
    }
    for &key in keys.iter().filter(|key| key.time > last) {
        let shifted = Key {
            time: key.time + at(added),
            ..key
        };
        add(&mut out, shifted, data.manual.contains(&key.time));
    }
    preserve_shape(&mut out);
    out
}

/// When a neighbour changes at a join, pin just those arms whose
/// automatic slope would change. Leave ordinary interior keys automatic.
pub(super) fn preserve_shape(out: &mut Channel) {
    let automatic = smoothed(&out.curve);
    for (key, auto) in out.curve.keys().iter().zip(automatic.keys()) {
        if matches!(key.interpolation, Interpolation::Bezier { .. })
            && auto.interpolation != key.interpolation
        {
            out.manual.insert(key.time);
        }
    }
}

pub(in crate::anim) fn repeat(
    arena: &Arena,
    layer: EntityId,
    rate: Rate,
    selection: &Selection,
    cycle: Cycle,
    length: u32,
) -> Option<Edit> {
    let animation = arena.get_by_id(layer).ok()?.ext::<Animation>()?;
    let mut tracks = Tracks::new(arena, layer);
    let mut any = false;
    for name in channels(arena, layer) {
        let Some(curve) = animation.channel(&name) else {
            continue;
        };
        if curve
            .keys()
            .last()
            .is_none_or(|k| crate::anim::frame_index(k.time, rate) < i64::from(selection.start))
        {
            continue;
        }
        any |=
            tracks.update(&name, |data| {
                if curve.keys().first().is_some_and(|k| {
                    crate::anim::frame_index(k.time, rate) >= i64::from(selection.end)
                }) {
                    return shifted_channel(
                        data,
                        selection.end - 1,
                        i64::from(cycle.extra(selection.span())),
                        rate,
                    );
                }
                *data = repeated(data, rate, selection, cycle, length);
                true
            });
    }
    any.then(|| tracks.finish(arena, layer, tr!("repeat-selection")))
}
