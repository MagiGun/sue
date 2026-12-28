//! Performance sidecars for an existing Cubism runtime model.
//! <https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/motion3.json.md>
//! <https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/exp3.json.md>
//! <https://github.com/Live2D/CubismSpecs/blob/master/FileFormats/model3.json.md>

use super::super::{Channel, Pose, Rig};
use crate::anim::motion::Ease;
use serde_json::{Value, json};
use sue_io::zip::ZipWriter;

#[cfg(test)]
mod tests;

const MOTION: &str = "sue/motions/performance.motion3.json";
const REFERENCES: &str = "file-references.json";

// Sue channel, Cubism ID, scale and offset. Sue labels the canvas sides.
// Here L and R are the character's sides, with up positive for pitch and gaze.
// <https://docs.live2d.com/en/cubism-editor-manual/standard-parameter-list/>
#[derive(Clone, Copy)]
struct Parameter(Channel, &'static str, f64, f64);

const PARAMETERS: [Parameter; 16] = [
    Parameter(Channel::HeadYaw, "ParamAngleX", 1., 0.),
    Parameter(Channel::HeadPitch, "ParamAngleY", -1., 0.),
    Parameter(Channel::HeadRoll, "ParamAngleZ", 1., 0.),
    Parameter(Channel::GazeX, "ParamEyeBallX", 1., 0.),
    Parameter(Channel::GazeY, "ParamEyeBallY", -1., 0.),
    Parameter(Channel::BlinkR, "ParamEyeLOpen", -1., 1.),
    Parameter(Channel::BlinkL, "ParamEyeROpen", -1., 1.),
    Parameter(Channel::BrowR, "ParamBrowLY", 1., 0.),
    Parameter(Channel::BrowL, "ParamBrowRY", 1., 0.),
    Parameter(Channel::Smile, "ParamMouthForm", 1., 0.),
    Parameter(Channel::MouthOpen, "ParamMouthOpenY", 1., 0.),
    Parameter(Channel::BodyLean, "ParamBodyAngleZ", 10., 0.),
    Parameter(Channel::Breath, "ParamBreath", 1., 0.),
    Parameter(Channel::Hair, "ParamHairFront", 1., 0.),
    Parameter(Channel::Hair, "ParamHairSide", 1., 0.),
    Parameter(Channel::Hair, "ParamHairBack", 1., 0.),
];

impl Parameter {
    fn map(self, value: f32) -> f64 {
        f64::from(value) * self.2 + self.3
    }

    fn value(self, pose: Pose) -> f64 {
        self.map(pose.get(self.0))
    }
}

/// Write a ZIP with one motion, expression snapshots and merge instructions.
/// The receiving model supplies its own artwork, deformers and physics.
///
/// # Errors
/// Fails if the source rig or its expression list is invalid.
pub fn encode(rig: &Rig) -> Result<Vec<u8>, String> {
    if !rig.valid() {
        return Err(tr!("avatar-invalid"));
    }
    let mut zip = ZipWriter::new();
    zip.add_text(MOTION, &motion(rig).to_string());

    let current = [(tr!("avatar-sidecar-current"), rig.pose)];
    let expressions = if rig.expressions.is_empty() {
        &current[..]
    } else {
        &rig.expressions[..]
    };
    let mut files = Vec::with_capacity(expressions.len());
    for (i, (name, pose)) in expressions.iter().enumerate() {
        // Names are JSON data only. Never use an artist's text as a path.
        let file = format!("sue/expressions/{:02}.exp3.json", i + 1);
        let params =
            PARAMETERS.map(|p| json!({"Id": p.1, "Value": p.value(*pose), "Blend": "Overwrite"}));
        let expression = json!({
            "Version": 3, "Type": "Live2D Expression",
            "FadeInTime": 0.2, "FadeOutTime": 0.2, "Parameters": params
        });
        zip.add_text(&file, &expression.to_string());
        files.push(json!({"Name": name, "File": file}));
    }
    let references = json!({"FileReferences": {
        "Motions": {"Sue": [{"File": MOTION, "FadeInTime": 0, "FadeOutTime": 0}]},
        "Expressions": files
    }});
    zip.add_text(REFERENCES, &format!("{references:#}"));
    zip.add_text("README.txt", &instructions());
    Ok(zip.finish())
}

fn motion(rig: &Rig) -> Value {
    let frames = rig.take.frames();
    let fps = rig.take.fps();
    let time = |frame: u32| f64::from(frame - 1) / f64::from(fps);
    let mut keys = rig.take.keys();
    if keys.is_empty() {
        // Generated idle is procedural. Keep each displayed sample and
        // interpolate between samples, including the last to first.
        keys = (1..=frames)
            .map(|i| (i, rig.pose_at_frame(f64::from(i)), Ease::Linear))
            .collect();
    }

    // Make the cut through the wraparound segment explicit. Cubism starts
    // at time zero and needs a closing point at the full loop duration.
    let (first, after, _) = keys[0];
    let (last, before, ease) = keys[keys.len() - 1];
    let seam = rig.pose_at_frame(1.);
    let split = f64::from(frames + 1 - last) / f64::from(frames + first - last);
    if first > 1 {
        keys.insert(0, (1, seam, ease));
    }
    keys.push((frames + 1, seam, ease));

    let mut segments = 0;
    let mut points = PARAMETERS.len(); // initial point per curve
    let mut curves = Vec::with_capacity(PARAMETERS.len());
    for p in PARAMETERS {
        let mut flat = vec![json!(0), json!(p.value(seam))];
        for pair in keys.windows(2) {
            let (a, start, easing) = pair[0];
            let (b, end, _) = pair[1];
            match easing {
                Ease::Linear => flat.push(json!(0)),
                Ease::Hold => flat.push(json!(2)),
                Ease::Smooth => {
                    // Sue smoothstep is a restricted cubic with flat tangents.
                    // Split its value handles by de Casteljau when frame 1
                    // falls between poses. Resetting both to the seam value
                    // would introduce a pause midway through the gesture.
                    let mut y1 = p.value(start);
                    let mut y2 = p.value(end);
                    if first > 1 && (a == 1 || b == frames + 1) {
                        let left = p.value(before);
                        let right = p.value(after);
                        if a == 1 {
                            y1 = right + (left - right) * (1. - split).powi(2);
                        } else {
                            y2 = left + (right - left) * split.powi(2);
                        }
                    }
                    let third = (time(b) - time(a)) / 3.;
                    flat.extend([
                        json!(1),
                        json!(time(a) + third),
                        json!(y1),
                        json!(time(b) - third),
                        json!(y2),
                    ]);
                    points += 2;
                }
            }
            flat.extend([json!(time(b)), json!(p.value(end))]);
            segments += 1;
            points += 1;
        }
        curves.push(json!({"Target": "Parameter", "Id": p.1, "Segments": flat}));
    }
    json!({
        "Version": 3,
        "Meta": {
            "Duration": time(frames + 1), "Fps": fps, "Loop": true,
            "AreBeziersRestricted": true, "FadeInTime": 0, "FadeOutTime": 0,
            "CurveCount": curves.len(), "TotalSegmentCount": segments,
            "TotalPointCount": points, "UserDataCount": 0, "TotalUserDataSize": 0
        },
        "Curves": curves, "UserData": []
    })
}

fn instructions() -> String {
    let mut text = [
        tr!("avatar-sidecar-title"),
        tr!("avatar-sidecar-copy"),
        tr!("avatar-sidecar-vts"),
        tr!("avatar-sidecar-merge"),
        tr!("avatar-sidecar-play"),
        tr!("avatar-sidecar-sides"),
        tr!("avatar-sidecar-limits"),
        tr!("avatar-sidecar-map"),
    ]
    .join("\n\n");
    text.push('\n');
    for p @ Parameter(channel, id, scale, offset) in PARAMETERS {
        let stops = channel.axis();
        let a = p.map(stops[0]);
        let b = p.map(stops[stops.len() - 1]);
        text.push_str(&format!(
            "{}\t{id}\t{scale}\t{offset}\t[{}, {}]\n",
            channel.id(),
            a.min(b),
            a.max(b)
        ));
    }
    text
}
