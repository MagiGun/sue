//! Nested, replayable settings keep shadow tint and camera following
//! independent of placement fields on the same World tool.
use super::{Light, Value, json};

pub(super) const MAX_POINTS: usize = 64;
pub(super) const SIDE: u32 = 1024;

const NUMBERS: [(&str, f64, f64, &str); 7] = [
    (
        "angle",
        -180.,
        180.,
        "World azimuth in degrees. Zero is +Z and 90 is +X.",
    ),
    ("elevation", -89., 89., "Degrees above the ground plane."),
    ("intensity", 0., 2., "Direct light strength."),
    ("ambient", 0., 1., "Light on unlit surfaces."),
    (
        "follow",
        0.,
        1.,
        "Fraction of camera yaw added to the world angle.",
    ),
    (
        "opacity",
        0.,
        1.,
        "Cast shadow opacity before direct and ambient light.",
    ),
    ("softness", 0., 1., "Width of the soft shadow edge."),
];

pub(in super::super) fn extend_schema(properties: &mut Value) {
    let mut controls = json!({
        "enabled":{"type":"boolean","description":"Use the shared light across the whole shot. False restores each model's local lighting without erasing keys."},
        "tint":{"type":"array","minItems":3,"maxItems":3,
            "items":{"type":"number","minimum":0,"maximum":1},
            "description":"Shadow multiply color [red,green,blue] in normalized sRGB. Black is darkest."}
    });
    for (field, lo, hi, help) in NUMBERS {
        controls[field] = json!({"type":"number","minimum":lo,"maximum":hi,"description":help});
    }
    properties["lighting"] = json!({
        "type":"object","additionalProperties":false,"minProperties":1,"properties":controls,
        "description":"Partial shared light settings. Keep omitted controls at their sampled values. With animation, set_light accepts enabled alone. Use key_light for numeric fields."
    });
    properties["casts"] = json!({"type":"boolean","description":"set_shadows only. Models cast by default. Drawing planes opt in using the sampled artwork alpha."});
    properties["receives"] = json!({"type":"boolean","description":"set_shadows only. Accept shadows from other members. Defaults to true."});
    properties["replace"] = json!({"type":"boolean","description":"Set true to overwrite light keys at an occupied frame or authorize resetting manual handles with ease_light."});
    properties["offset"] = json!({"type":"integer","minimum":0,"description":"Use next_offset from light to inspect another page of light keys."});
    properties["points"] = json!({
        "type":"array","minItems":1,"maxItems":MAX_POINTS,
        "items":{"type":"array","minItems":2,"maxItems":2,
            "items":{"type":"integer","minimum":0}},
        "description":"preview_light only. Sample [x,y] pixels of the isolated World camera in native picture coordinates before scaling."
    });
    properties["side"] = json!({"type":"integer","minimum":1,"maximum":SIDE,
        "description":"preview_light only. Include a PNG of the isolated camera, longest side in pixels. No paper, outer layers or camera layer effects."});
}

fn number(raw: &Value, name: &str, lo: f64, hi: f64) -> Result<f32, String> {
    raw.as_f64()
        .filter(|value| (lo..=hi).contains(value))
        .map(|value| value as f32)
        .ok_or_else(|| format!("Use {name} from {lo} through {hi}."))
}

pub(super) fn controls(mut source: Light, value: &Value) -> Result<Light, String> {
    let object = value
        .as_object()
        .filter(|fields| !fields.is_empty())
        .ok_or("Supply at least one shared light setting.")?;
    for name in object.keys() {
        if !matches!(name.as_str(), "enabled" | "tint")
            && !NUMBERS.iter().any(|(field, ..)| *field == name.as_str())
        {
            return Err(format!("Unexpected shared light setting {name}."));
        }
    }
    let targets = [
        &mut source.angle,
        &mut source.elevation,
        &mut source.intensity,
        &mut source.ambient,
        &mut source.follow,
        &mut source.opacity,
        &mut source.softness,
    ];
    for ((name, lo, hi, _), target) in NUMBERS.into_iter().zip(targets) {
        if let Some(raw) = object.get(name) {
            *target = number(raw, name, lo, hi)?;
        }
    }
    if let Some(raw) = object.get("enabled") {
        source.enabled = raw.as_bool().ok_or("Use true or false for enabled.")?;
    }
    if let Some(raw) = object.get("tint") {
        let color = raw
            .as_array()
            .filter(|rgb| rgb.len() == 3)
            .ok_or("Use a shadow tint of [red,green,blue].")?;
        for (target, value) in source.tint.iter_mut().zip(color) {
            *target = number(value, "each tint channel", 0., 1.)?;
        }
    }
    Ok(source)
}
