//! Inochi Session 0.8.1 plays `tracking_lost` when its active zone stays
//! empty. Its fade uses length minus leadOut, so always leave an outro.
//! See <https://github.com/Inochi2D/inochi-session/blob/v0.8.1/source/session/scene/package.d>
//! and the 0.8.2 SDK's core/animation/animation.d.
use super::super::{Channel, Pose, Take};
use super::{Puppet, Session, control_id};
use crate::anim::motion::Ease;
use serde_json::{Value, json, to_writer};
use std::borrow::Cow;

const FALLBACK: &str = "tracking_lost";
const PERFORMANCE: &str = "Performance";
const LIVE: &str = "Live - ";
pub(super) const KEY: &[u8] = b"com.inochi2d.inochi-session.animations";

// Newer Session uses event masks instead of a special animation name.
// Sleep (4) starts the idle loop. Idle (2) must release it immediately,
// otherwise a returning performer waits through the rest of the loop.
// Preserve the artist's order on the player's animation panel.
pub(super) fn controls(session: Session<'_>) -> serde_json::Result<Vec<u8>> {
    let mut rows = vec![json!({
        "name":FALLBACK,"loop":true,"triggerType":"Event",
        "playEvent":4,"stopEvent":0,"fullStopEvent":2
    })];
    for (name, _) in manual(session) {
        rows.push(json!({"name":name,"loop":true,"triggerType":"None"}));
    }
    serde_json::to_vec(&rows)
}

enum Manual<'a> {
    Motion(&'a Take),
    Expression(Pose),
    Live(Pose),
}

// Keep the SDK's animation names and Session's playback controls in sync.
// Only reserve Performance when a take exists, preserving older exports.
fn manual(session: Session<'_>) -> impl Iterator<Item = (Cow<'_, str>, Manual<'_>)> {
    let rig = session.rig;
    let motion = !rig.take.is_empty();
    let live = session.options.live_expressions;
    let first = motion.then_some((Cow::Borrowed(PERFORMANCE), Manual::Motion(&rig.take)));
    let poses = rig
        .expressions
        .iter()
        .map(move |(name, pose)| (clip_name(name, motion, live), Manual::Expression(*pose)));
    // Full poses keep their places. Extra clips follow, in artist order.
    let extras = rig.expressions.iter().filter_map(move |(name, pose)| {
        if !live {
            return None;
        }
        let face = live_pose(*pose)?;
        Some((Cow::Owned(format!("{LIVE}{name}")), Manual::Live(face)))
    });
    first.into_iter().chain(poses).chain(extras)
}

pub(super) fn names(session: Session<'_>) -> Vec<String> {
    std::iter::once(FALLBACK.to_owned())
        .chain(manual(session).map(|(name, _)| name.into_owned()))
        .collect()
}

fn clip_name(name: &str, motion: bool, live: bool) -> Cow<'_, str> {
    if name == FALLBACK
        || (motion && name == PERFORMANCE)
        || (live && name.starts_with(LIVE))
        || name.starts_with("expr.")
    {
        format!("expr.{name}").into()
    } else {
        name.into()
    }
}

// Overlay only the painted expression. A saved head tilt, open mouth or
// gaze is useful in a still pose but would fight someone looking or talking.
pub(super) fn live_pose(pose: Pose) -> Option<Pose> {
    use Channel::{BlinkL, BlinkR, BrowL, BrowR, Smile};
    let mut face = Pose::default();
    for channel in [BlinkL, BlinkR, BrowL, BrowR, Smile] {
        face.set(channel, pose.get(channel));
    }
    (face != Pose::default()).then_some(face)
}

pub(super) fn write(
    out: &mut Vec<u8>,
    puppet: &Puppet,
    performance: Option<Session<'_>>,
) -> serde_json::Result<()> {
    out.push(b'{');
    if let Some(session) = performance {
        to_writer(&mut *out, FALLBACK)?;
        out.push(b':');
        to_writer(&mut *out, &idle(puppet))?;
        for (name, clip) in manual(session) {
            out.push(b',');
            to_writer(&mut *out, &name)?;
            out.push(b':');
            let animation = match clip {
                Manual::Motion(take) => motion(puppet, take),
                Manual::Expression(pose) => hold(puppet, pose, false),
                Manual::Live(pose) => hold(puppet, pose, true),
            };
            to_writer(&mut *out, &animation)?;
        }
    }
    out.push(b'}');
    Ok(())
}

fn animation(
    puppet: &Puppet,
    timestep: f64,
    lead_in: u32,
    lead_out: u32,
    keys: &[(u32, Pose)],
    additive: bool,
) -> Value {
    let lanes: Vec<_> = puppet
        .parameters
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let channel = Channel::named(&p.id)?;
            // Only an overlay may leave a channel in the tracker's hands.
            // A disconnected source can keep reporting its last expression.
            if additive && keys.iter().all(|(_, sample)| sample.get(channel) == 0.) {
                return None;
            }
            let mut keyframes = Vec::new();
            for (index, &(frame, sample)) in keys.iter().enumerate() {
                let value = sample.get(channel);
                // Preserve intervals of held values, eliding only their interiors.
                // Keep the explicit loop boundaries even on a held
                // lane, so players can seek or cut the loop exactly.
                if frame != lead_in
                    && frame != lead_out
                    && index > 0
                    && index + 1 < keys.len()
                    && keys[index - 1].1.get(channel) == value
                    && keys[index + 1].1.get(channel) == value
                {
                    continue;
                }
                keyframes.push(json!({"frame":frame,"value":value,"tension":0.5}));
            }
            Some(json!({
                "uuid":control_id(i),"target":0,"interpolation":"Linear",
                "merge_mode":if additive {"Additive"} else {"Forced"},"keyframes":keyframes
            }))
        })
        .collect();
    json!({
        "timestep":timestep,"additive":additive,"animationWeight":1.,
        "length":keys.last().map_or(1,|(frame,_)|frame+1),"leadIn":lead_in,"leadOut":lead_out,"lanes":lanes
    })
}

// The 0.8 SDK stores a float and truncates its reciprocal for the FPS
// display. Rounding the step up would show 29 fps for a 30 fps take.
fn timestep(fps: u32) -> f64 {
    let exact = f64::from(fps).recip();
    let step = exact as f32;
    if f64::from(step) > exact {
        f64::from(step.next_down())
    } else {
        exact
    }
}

#[test]
fn sdk_reads_the_authored_frame_rate() {
    for fps in 1..=120 {
        let stored = f64::from(timestep(fps) as f32);
        // Both 0.8.2 and 0.8.6 truncate this expression in player.d.
        assert_eq!((1000. / (stored * 1000.)) as u32, fps);
        assert!((stored * f64::from(fps) - 1.).abs() < f64::from(f32::EPSILON));
    }
}

// Both 0.8 players round the cursor before testing leadOut. Use the
// largest even number of ticks per source frame that fits in 120 Hz.
// No extra samples are needed for the intervening ticks. On very long
// takes, accumulated float error can skip the 0.8.2 stop tick even at
// a steady 30 Hz, so keep that clock at or below the display rate.
fn grid(fps: u32, frames: u32) -> (u32, u32, u32) {
    let stride = if frames > 80 * fps {
        30 / fps
    } else {
        2 * (60 / fps)
    };
    let rate = fps * stride;
    let period = frames * stride;
    // SDK 0.8.2 needs to land on the final rounded tick to stop. Align
    // both the first release and releases after wrapping to the 30 Hz
    // display grid. Prefer an extra refresh over a near half-tick tie.
    let aligned = |refresh: u32| {
        let remainder = refresh * rate % 30;
        refresh + u32::from(remainder > 10 && remainder < 20)
    };
    let tick = |refresh: u32| (refresh * rate + 15) / 30;
    let release = aligned(((period + 2) * 30).div_ceil(rate));
    let finish = tick(release);
    let lead = tick(aligned(release + 1)) - finish;
    (stride, lead, finish - period)
}

#[test]
fn sparse_ticks_preserve_the_loop_period_and_stop_at_common_refresh_rates() {
    for fps in [1, 12, 16, 18, 24, 30, 60] {
        for frames in [3, 72, 360] {
            let (stride, start, tail) = grid(fps, frames);
            let end = start + frames * stride;
            let step = timestep(fps * stride) as f32;
            for hz in [30, 60, 90, 120, 144] {
                let delta = 1. / hz as f32;
                for origin in [0, start] {
                    let mut cursor = origin as f32 * step;
                    let mut elapsed = 0;
                    while (cursor / step).round() < end as f32 {
                        cursor += delta;
                        elapsed += 1;
                    }
                    if frames == 72 && origin == start {
                        let duration = frames as f32 / fps as f32;
                        assert!((elapsed as f32 * delta - duration).abs() <= delta + 0.00001);
                    }
                    while (cursor / step).round() < (end + tail) as f32 {
                        cursor += delta;
                    }
                    assert_eq!(
                        (cursor / step).round() as u32,
                        end + tail,
                        "{frames} at {fps}/{hz}"
                    );
                }
            }
        }
    }
}

fn motion(puppet: &Puppet, take: &Take) -> Value {
    let (stride, start, tail) = grid(take.fps(), take.frames());
    let end = start + take.frames() * stride;
    let mut keys = Vec::with_capacity(take.frames() as usize + 4);
    keys.push((0, Pose::default()));
    let mut outgoing = take.keyframes().last().map(|key| key.2);
    for index in 0..=take.frames() {
        let frame = 1 + index % take.frames();
        let tick = start + index * stride;
        if let Some((_, ease)) = take.key(frame) {
            // SDK Stepped returns the preceding value even on the exact
            // key. Hold through the last tick of each outgoing Hold
            // interval instead, including a cut across the loop seam.
            if index > 0 && outgoing == Some(Ease::Hold) {
                keys.push((tick - 1, keys.last().unwrap().1));
            }
            outgoing = Some(ease);
        }
        keys.push((tick, take.sample(f64::from(frame))));
    }
    // Leave a neutral plateau in case the last playback update rounds
    // up from a fractional position just short of the final key.
    keys.push((end + tail - 1, Pose::default()));
    keys.push((end + tail, Pose::default()));
    animation(
        puppet,
        timestep(take.fps() * stride),
        start,
        end,
        &keys,
        false,
    )
}

fn hold(puppet: &Puppet, pose: Pose, additive: bool) -> Value {
    let zero = Pose::default();
    // Let an external player play through once or hold until released.
    animation(
        puppet,
        timestep(30),
        6,
        36,
        &[(0, zero), (6, pose), (36, pose), (42, zero)],
        additive,
    )
}

fn idle(puppet: &Puppet) -> Value {
    const PRE: u32 = 12;
    const PERIOD: u32 = 180;
    let zero = Pose::default();
    let mut keys = vec![(0, zero)];
    // A subdued version of the six-second Sue preview, with full blinks.
    // Blink onsets and closures get denser samples than the body.
    for frame in 0..=PERIOD {
        if !frame.is_multiple_of(6) && !(35..=45).contains(&frame) && !(137..=147).contains(&frame)
        {
            continue;
        }
        let mut pose = zero.performed((frame % PERIOD) as f32 / 30., None, 0.);
        for channel in Channel::ALL {
            let v = pose.get(channel);
            let amount = match channel {
                Channel::BlinkL | Channel::BlinkR => {
                    if v > 0.90 {
                        1.
                    } else {
                        v
                    }
                }
                Channel::Breath => v * 0.7,
                _ => v * 0.28,
            };
            pose.set(channel, amount);
        }
        keys.push((PRE + frame, pose));
    }
    keys.push((PRE + PERIOD + PRE, zero));
    animation(puppet, timestep(30), PRE, PRE + PERIOD, &keys, false)
}
