//! Optional tablet controls for the same replay pipeline as a physical pen.
//! No changes are made to the artist's actual sub tool.

use serde_json::{Value, json};
use sue_brush::input::Sample;
use sue_model::brush::{Binding, BrushPreset, BrushRegistry, ParamDef, Unit, param};

// Limit per-point values to amounts that cannot expand a brush beyond
// its declared diameter, scatter further, or increase the planning cost.
fn range(param: &ParamDef) -> Option<[f32; 2]> {
    if param.key == param::ANGLE {
        Some([param.min, param.max])
    } else if param.key == param::SIZE || (param.unit == Unit::Share && param.min >= 0.) {
        Some([0., 1.])
    } else {
        None
    }
}

pub(super) fn controls() -> Value {
    let registry = BrushRegistry::standard();
    let inputs: Vec<_> = registry.inputs().map(|d| d.key.as_str()).collect();
    let mut properties = json!({});
    for def in registry.params() {
        if let Some([lo, hi]) = range(def) {
            let value = json!({"type":"number","minimum":lo,"maximum":hi});
            properties[&def.key] = json!({
                "type":"object","required":["input"],"additionalProperties":false,
                "properties":{"input":{"type":"string","enum":inputs},"min":value,"max":value}
            });
        }
    }
    json!({
        "type":"object", "additionalProperties":false, "properties":properties,
        "description":"Optional overrides for this stroke or batch. Each named control replaces its preset dynamics. Use input plus optional min and max multipliers (0 to 1). Angle adds degrees (0 to 360 by default). Example: {\"flow\":{\"input\":\"pressure\",\"min\":0.1},\"angle\":{\"input\":\"twist\"}}"
    })
}

#[derive(Clone)]
pub(super) struct Pen {
    pub speed: f64,
    bindings: Vec<Binding>,
}

impl Pen {
    pub fn read(args: &Value, parent: Option<&Self>) -> Result<Self, String> {
        let mut pen = parent.cloned().unwrap_or(Self {
            speed: 1500.,
            bindings: Vec::new(),
        });
        if let Some(value) = args.get("speed") {
            pen.speed = number(value, 100., 12_000., "speed")?;
        }
        if let Some(controls) = args.get("controls") {
            let registry = BrushRegistry::standard();
            for (key, spec) in controls.as_object().ok_or("controls must be an object.")? {
                let [lo, hi] = registry
                    .param(key)
                    .and_then(range)
                    .ok_or_else(|| format!("Unsupported brush control {key:?}."))?;
                super::fields(spec, &["input", "min", "max"])?;
                let input = spec["input"]
                    .as_str()
                    .filter(|s| registry.input(s).is_some())
                    .ok_or("Choose a registered pen input for each brush control.")?;
                let endpoint = |name: &str, default: f32| -> Result<f32, String> {
                    match spec.get(name) {
                        Some(v) => Ok(number(v, lo.into(), hi.into(), key)? as f32),
                        None => Ok(default),
                    }
                };
                let binding =
                    Binding::new(key, input).range(endpoint("min", 0.)?, endpoint("max", hi)?);
                pen.bindings.retain(|b| b.param != *key);
                pen.bindings.push(if key == param::ANGLE {
                    binding.added()
                } else {
                    binding
                });
            }
        }
        Ok(pen)
    }

    pub fn apply(&self, preset: &mut BrushPreset) {
        for binding in &self.bindings {
            preset.dynamics.retain(|old| old.param != binding.param);
            preset.dynamics.push(binding.clone());
        }
    }
}

fn number(v: &Value, lo: f64, hi: f64, name: &str) -> Result<f64, String> {
    v.as_f64()
        .filter(|n| (lo..=hi).contains(n))
        .ok_or_else(|| format!("{name} must be between {lo} and {hi}."))
}

#[derive(Clone, Copy)]
pub(super) struct Pose {
    tilt: Option<[f32; 2]>,
    twist: Option<f32>,
}

impl Pose {
    pub fn read(p: &[Value], last: Option<Sample>) -> Result<Self, String> {
        let tilt = if p.len() >= 5 {
            Some([
                number(&p[3], -1., 1., "tilt X")? as f32,
                number(&p[4], -1., 1., "tilt Y")? as f32,
            ])
        } else {
            last.and_then(|s| s.tilt)
        };
        let twist = match p.get(5) {
            Some(v) => Some(number(v, 0., 360., "twist")? as f32),
            None => last.and_then(|s| s.twist),
        };
        Ok(Self { tilt, twist })
    }

    pub fn at(self, mut sample: Sample, previous: Option<Sample>, t: f32) -> Sample {
        sample.tilt = self.tilt.map(|end| {
            let start = previous.and_then(|s| s.tilt).unwrap_or([0.; 2]);
            [0, 1].map(|i| start[i] + (end[i] - start[i]) * t)
        });
        sample.twist = self.twist.map(|end| {
            let start = previous.and_then(|s| s.twist).unwrap_or(0.);
            let delta = (end - start).rem_euclid(360.);
            (start + if delta > 180. { delta - 360. } else { delta } * t).rem_euclid(360.)
        });
        sample
    }
}
