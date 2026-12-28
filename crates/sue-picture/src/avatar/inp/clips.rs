//! Inochi Session 0.8.1 plays `tracking_lost` when its active zone stays
//! empty. Its fade uses length minus leadOut, so always leave an outro.
//! See <https://github.com/Inochi2D/inochi-session/blob/v0.8.1/source/session/scene/package.d>
//! and the 0.8.2 SDK's core/animation/animation.d.
use super::super::{Channel, Pose};
use super::{Puppet, control_id};
use serde_json::{Value, json, to_writer};

const FALLBACK: &str = "tracking_lost";
pub(super) const KEY: &[u8] = b"com.inochi2d.inochi-session.animations";

// Newer Session uses event masks instead of a special animation name.
// Sleep (4) starts the idle loop. Idle (2) must release it immediately,
// otherwise a returning performer waits through the rest of the loop.
// Preserve the artist's order on the player's animation panel.
pub(super) fn controls(expressions: &[(String, Pose)]) -> serde_json::Result<Vec<u8>> {
    let mut rows = vec![json!({
        "name":FALLBACK,"loop":true,"triggerType":"Event",
        "playEvent":4,"stopEvent":0,"fullStopEvent":2
    })];
    for (name, _) in expressions {
        rows.push(json!({"name":clip_name(name),"loop":true,"triggerType":"None"}));
    }
    serde_json::to_vec(&rows)
}

fn clip_name(name: &str) -> std::borrow::Cow<'_, str> {
    // Escape the reserved name and the escape prefix to avoid collisions.
    if name == FALLBACK || name.starts_with("expr.") {
        format!("expr.{name}").into()
    } else {
        name.into()
    }
}

pub(super) fn write(
    out: &mut Vec<u8>,
    puppet: &Puppet,
    expressions: Option<&[(String, Pose)]>,
) -> serde_json::Result<()> {
    out.push(b'{');
    if let Some(expressions) = expressions {
        to_writer(&mut *out, FALLBACK)?;
        out.push(b':');
        to_writer(&mut *out, &idle(puppet))?;
        for (name, pose) in expressions {
            out.push(b',');
            to_writer(&mut *out, &clip_name(name))?;
            out.push(b':');
            to_writer(&mut *out, &hold(puppet, *pose))?;
        }
    }
    out.push(b'}');
    Ok(())
}

fn animation(
    puppet: &Puppet,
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
        "timestep":1.0/30.0,"additive":false,"animationWeight":1.,
        "length":keys.last().map_or(1,|(frame,_)|frame+1),"leadIn":lead_in,"leadOut":lead_out,"lanes":lanes
    })
}

fn hold(puppet: &Puppet, pose: Pose) -> Value {
    let zero = Pose::default();
    // Let an external player play through once or hold until released.
    animation(
        puppet,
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
    animation(puppet, PRE, PRE + PERIOD, &keys, false)
}
