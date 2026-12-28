//! Inochi Session tracking rows resolve parameters by UUID. A display
//! name by itself creates an unassigned row in the Tracking panel.
//!
//! See <https://github.com/Inochi2D/inochi-session/blob/v0.8.7/source/session/tracking/package.d>
//! and <https://github.com/Inochi2D/facetrack-d/tree/v0.8.0/source/ft/adaptors>.

use super::{Puppet, control_id};
use serde_json::json;

pub(super) const KEY: &[u8] = b"com.inochi2d.inochi-session.bindings";

pub(super) fn bindings(puppet: &Puppet) -> serde_json::Result<Vec<u8>> {
    let rows: Vec<_> = puppet
        .parameters
        .iter()
        .enumerate()
        .map(|(index, control)| {
            let id = control.id.as_str();
            let param = control_id(index);
            if let Some(code) = expression(id) {
                return json!({
                    "name": control.name,"param":param,"axis":0,"dampenLevel":0,
                    "sourceName":"","sourceDisplayName":"","sourceType":"Blendshape",
                    "bindingType":"ExpressionBinding","expression":code,
                });
            }
            let range = [control.axis[0], control.axis[control.axis.len() - 1]];
            // Head rotations arrive in degrees. Session supplies the performer's
            // left and right. Sue names the sides as seen on the canvas.
            let (source, kind, input, output, inverse, delay) = match id {
                "head_yaw" => ("Head", "BoneRotYaw", range, range, false, 0),
                "head_pitch" => ("Head", "BoneRotPitch", range, range, false, 0),
                "head_roll" => ("Head", "BoneRotRoll", range, range, false, 0),
                "blink_l" => ("ftEyeBlinkRight", "Blendshape", [0., 1.], range, false, 0),
                "blink_r" => ("ftEyeBlinkLeft", "Blendshape", [0., 1.], range, false, 0),
                "mouth_open" => ("ftMouthOpen", "Blendshape", [0., 1.], range, false, 0),
                // A small delayed response makes accessories and hair follow
                // the performer's motion. All three rows remain editable.
                "body_lean" => ("Head", "BoneRotRoll", [-30., 30.], [-0.42, 0.42], false, 3),
                "hair" => ("Head", "BoneRotYaw", [-30., 30.], [-0.24, 0.24], true, 5),
                "accessory" => ("Head", "BoneRotRoll", [-30., 30.], [-0.30, 0.30], true, 6),
                _ => ("", "Blendshape", [0., 1.], range, false, 0),
            };
            json!({
                "name": control.name, "sourceName":source,"sourceDisplayName":source,
                "sourceType":kind,"bindingType":"RatioBinding",
                "param":param,"axis":0,"dampenLevel":delay,"inverse":inverse,
                "inRange":input,"outRange":output,
            })
        })
        .collect();
    serde_json::to_vec(&rows)
}

// Only fixed math enters the player's expression engine. Never interpolate
// user text, even the parameter name. Missing tracker inputs evaluate to 0.
// Signed channels use 0.5 at rest. Gaze is up-positive in facetrack-d.
// OpenSeeFace exposes gaze bones and signed corner lifts. VTS adapters
// supply normalized gaze and several spellings of the raw ARKit shapes.
fn expression(id: &str) -> Option<&'static str> {
    Some(match id {
        "breath" => "0.5-0.5*cos(time()*1.30899694)",
        "gaze_x" => concat!(
            "clamp(0.5+0.25*(BLEND('ftEyeXLeft')+BLEND('ftEyeXRight'))",
            "+(YAW('LeftGaze')+YAW('RightGaze'))/100,0,1)"
        ),
        "gaze_y" => concat!(
            "clamp(0.5-0.25*(BLEND('ftEyeYLeft')+BLEND('ftEyeYRight'))",
            "-(PITCH('LeftGaze')+PITCH('RightGaze'))/80,0,1)"
        ),
        "brow_l" => concat!(
            "clamp(0.5+0.5*(BLEND('eyebrowUpDownRight')",
            "+BLEND('BrowOuterUpRight')+0.5*BLEND('BrowInnerUp')-BLEND('BrowDownRight')",
            "+BLEND('browOuterUpRight')+BLEND('browOuterUp_R')",
            "+0.5*BLEND('browInnerUp')-BLEND('browDownRight')-BLEND('browDown_R')),0,1)"
        ),
        "brow_r" => concat!(
            "clamp(0.5+0.5*(BLEND('eyebrowUpDownLeft')",
            "+BLEND('BrowOuterUpLeft')+0.5*BLEND('BrowInnerUp')-BLEND('BrowDownLeft')",
            "+BLEND('browOuterUpLeft')+BLEND('browOuterUp_L')",
            "+0.5*BLEND('browInnerUp')-BLEND('browDownLeft')-BLEND('browDown_L')),0,1)"
        ),
        "smile" => concat!(
            "clamp(0.5*(BLEND('MouthSmileLeft')+BLEND('MouthSmileRight')",
            "+BLEND('mouthSmileLeft')+BLEND('mouthSmileRight')+BLEND('mouthSmile_L')+BLEND('mouthSmile_R')",
            "-BLEND('mouthCornerUpDownLeft')-BLEND('mouthCornerUpDownRight')),0,1)"
        ),
        _ => return None,
    })
}
