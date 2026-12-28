//! Inochi Session 0.8.1 plays `tracking_lost` when its active zone stays
//! empty. Its fade uses length minus leadOut, so always leave an outro.
//! See <https://github.com/Inochi2D/inochi-session/blob/v0.8.1/source/session/scene/package.d>
//! and the 0.8.2 SDK's core/animation/animation.d.
use super::super::{Channel, Pose, Rig, Take};
use super::{Puppet, control_id};
use serde_json::{Value, json, to_writer};
use std::borrow::Cow;

const FALLBACK: &str = "tracking_lost";
const PERFORMANCE: &str = "Performance";
const PREVIEW_STEP: f64 = 1.0 / 30.0;
pub(super) const KEY: &[u8] = b"com.inochi2d.inochi-session.animations";

// Newer Session uses event masks instead of a special animation name.
// Sleep (4) starts the idle loop. Idle (2) must release it immediately,
// otherwise a returning performer waits through the rest of the loop.
// Preserve the artist's order on the player's animation panel.
pub(super) fn controls(rig: &Rig) -> serde_json::Result<Vec<u8>> {
    let mut rows = vec![json!({
        "name":FALLBACK,"loop":true,"triggerType":"Event",
        "playEvent":4,"stopEvent":0,"fullStopEvent":2
    })];
    for (name, _) in manual(rig) {
        rows.push(json!({"name":name,"loop":true,"triggerType":"None"}));
    }
    serde_json::to_vec(&rows)
}

enum Manual<'a> {
    Motion(&'a Take),
    Expression(Pose),
}

// Keep the SDK's animation names and Session's playback controls in sync.
// Only reserve Performance when a take exists, preserving older exports.
fn manual(rig: &Rig) -> impl Iterator<Item = (Cow<'_, str>, Manual<'_>)> {
    let motion = !rig.take.is_empty();
    let first = motion.then_some((Cow::Borrowed(PERFORMANCE), Manual::Motion(&rig.take)));
    first.into_iter().chain(
        rig.expressions
            .iter()
            .map(move |(name, pose)| (clip_name(name, motion), Manual::Expression(*pose))),
    )
}

fn clip_name(name: &str, motion: bool) -> Cow<'_, str> {
    if name == FALLBACK || (motion && name == PERFORMANCE) || name.starts_with("expr.") {
        format!("expr.{name}").into()
    } else {
        name.into()
    }
}

pub(super) fn write(
    out: &mut Vec<u8>,
    puppet: &Puppet,
    performance: Option<&Rig>,
) -> serde_json::Result<()> {
    out.push(b'{');
    if let Some(rig) = performance {
        to_writer(&mut *out, FALLBACK)?;
        out.push(b':');
        to_writer(&mut *out, &idle(puppet))?;
        for (name, clip) in manual(rig) {
            out.push(b',');
            to_writer(&mut *out, &name)?;
            out.push(b':');
            let animation = match clip {
                Manual::Motion(take) => motion(puppet, take),
                Manual::Expression(pose) => hold(puppet, pose),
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
    all: bool,
) -> Value {
    let lanes: Vec<_> = puppet
        .parameters
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            let channel = Channel::named(&p.id)?;
            if !all && keys.iter().all(|(_, sample)| sample.get(channel) == 0.) {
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
                "merge_mode":"Forced","keyframes":keyframes
            }))
        })
        .collect();
    json!({
        "timestep":timestep,"additive":false,"animationWeight":1.,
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
    for fps in 1..=60 {
        let stored = f64::from(timestep(fps) as f32);
        // Both 0.8.2 and 0.8.6 truncate this expression in player.d.
        assert_eq!((1000. / (stored * 1000.)) as u32, fps);
        assert!((stored * f64::from(fps) - 1.).abs() < f64::from(f32::EPSILON));
    }
}

fn motion(puppet: &Puppet, take: &Take) -> Value {
    // The SDK loops before rendering leadOut. Put Sue frame 1 at SDK
    // key 1, bracket exactly N frame intervals and repeat frame 1 for
    // subframe interpolation. Leave one neutral key outside each end.
    let end = take.frames() + 1;
    let mut keys = Vec::with_capacity(end as usize + 2);
    keys.push((0, Pose::default()));
    for frame in 1..end {
        keys.push((frame, take.sample(f64::from(frame))));
    }
    keys.push((end, keys[1].1));
    keys.push((end + 1, Pose::default()));
    animation(puppet, timestep(take.fps()), 1, end, &keys, true)
}

fn hold(puppet: &Puppet, pose: Pose) -> Value {
    let zero = Pose::default();
    // Let an external player play through once or hold until released.
    animation(
        puppet,
        PREVIEW_STEP,
        6,
        36,
        &[(0, zero), (6, pose), (36, pose), (42, zero)],
        true,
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
    animation(puppet, PREVIEW_STEP, PRE, PRE + PERIOD, &keys, false)
}
