//! Temporary overrides on a resolved factory brush, before hashing and replay.

use serde_json::{Value, json};
use sue_brush::paint::{Behaviours, PaperChoice, field, key, wet::MixingSpace};
use sue_brush::texture;
use sue_model::BrushPreset;
use sue_model::brush::{EngineKind, param};

pub(super) fn schema() -> Value {
    json!({
        "type":"object", "minProperties":1, "additionalProperties":false,
        "description":"Temporary settings. Use action=list for supported fields and defaults. Each stroke inherits individual fields.",
        "properties":{
            "paper":{"type":"number","minimum":0,"maximum":1,"description":"Strength of the preset's paper. Zero removes the paper. Incompatible with controls.texture_strength."},
            "edge":{"type":"boolean","description":"Keep the preset's watercolor edge or turn it off. False also drops inherited pooling."},
            "pooling":{"type":"number","minimum":0,"maximum":1,"description":"Pigment pooling on an enabled watercolor edge. Zero keeps the standard edge."},
            "mixing":{"type":"string","enum":["rgb","pigment"],"description":"Mix with paint on this layer in RGB or with an approximate red, yellow and blue palette."}
        }
    })
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Overrides {
    paper: Option<f32>,
    edge: Option<bool>,
    pooling: Option<f32>,
    mixing: Option<MixingSpace>,
}

// Discovery and validation use the same native settings. Never add a new
// texture, pickup model or artificial edge to an unrelated brush.
fn supported(preset: &BrushPreset) -> Overrides {
    let mut options = Overrides::default();
    if preset.erase || matches!(preset.engine, EngineKind::Blend(_) | EngineKind::Ribbon) {
        return options;
    }
    let native = Behaviours::from_preset(preset);
    if let Some(texture) = native.texture
        && let PaperChoice::Builtin(name) = texture.paper
        && texture::BUILTIN.contains(&name.as_str())
    {
        options.paper = Some(texture.settings.strength);
    }
    // A standard edge on a pickup brush needs the size-aware wet finish.
    if native.watercolor.is_some()
        && preset
            .mix
            .is_none_or(|m| m.load > 0. && native.edge_follows_size)
    {
        options.edge = Some(true);
        if native.vivid.is_none() {
            options.pooling = Some(native.pooling);
        }
    }
    // At full load every dab lays fresh paint, with zero local pickup.
    if preset
        .mix
        .is_some_and(|m| m.amount > 0. && m.load > 0. && m.load < 1.)
    {
        options.mixing = Some(MixingSpace::of_preset(preset));
    }
    options
}

pub(super) fn defaults(preset: &BrushPreset) -> Value {
    let native = supported(preset);
    let mut out = json!({});
    if let Some(paper) = native.paper {
        out["paper"] = json!(paper);
    }
    if let Some(edge) = native.edge {
        out["edge"] = json!(edge);
    }
    if let Some(pooling) = native.pooling {
        out["pooling"] = json!(pooling);
    }
    if let Some(space) = native.mixing {
        out["mixing"] = json!(match space {
            MixingSpace::Classic => "rgb",
            MixingSpace::Pigment => "pigment",
        });
    }
    out
}

impl Overrides {
    pub(super) fn read(args: &Value, parent: Option<Self>) -> Result<Self, String> {
        let mut settings = parent.unwrap_or_default();
        let Some(spec) = args.get("medium") else {
            return Ok(settings);
        };
        super::fields(spec, &["paper", "edge", "pooling", "mixing"])?;
        if spec.as_object().is_none_or(|map| map.is_empty()) {
            return Err("Choose at least one medium setting.".into());
        }
        let share = |key: &str| {
            spec[key]
                .as_f64()
                .filter(|v| (0.0..=1.0).contains(v) && (*v == 0. || *v as f32 > 0.))
                .map(|v| v as f32)
                .ok_or_else(|| format!("medium.{key} must be a number from 0 to 1."))
        };
        if spec.get("paper").is_some() {
            settings.paper = Some(share("paper")?);
        }
        if let Some(edge) = spec.get("edge") {
            settings.edge = Some(edge.as_bool().ok_or("medium.edge must be true or false.")?);
            if settings.edge == Some(false) {
                settings.pooling = None;
            }
        }
        if spec.get("pooling").is_some() {
            if settings.edge == Some(false) {
                return Err("medium.pooling requires an enabled watercolor edge.".into());
            }
            settings.pooling = Some(share("pooling")?);
        }
        if let Some(space) = spec.get("mixing") {
            settings.mixing = Some(match space.as_str() {
                Some("rgb") => MixingSpace::Classic,
                Some("pigment") => MixingSpace::Pigment,
                _ => return Err("medium.mixing must be rgb or pigment.".into()),
            });
        }
        Ok(settings)
    }

    pub(super) fn apply(self, preset: &mut BrushPreset) -> Result<(), String> {
        if self == Self::default() {
            return Ok(());
        }
        let native = supported(preset);
        for (field, requested, available) in [
            ("paper", self.paper.is_some(), native.paper.is_some()),
            ("edge", self.edge.is_some(), native.edge.is_some()),
            ("pooling", self.pooling.is_some(), native.pooling.is_some()),
            ("mixing", self.mixing.is_some(), native.mixing.is_some()),
        ] {
            if requested && !available {
                return Err(format!(
                    "{} does not support medium.{field}. See action=list.",
                    preset.id
                ));
            }
        }
        if let Some(strength) = self.paper {
            if preset.bindings(param::TEXTURE_STRENGTH).any(|b| b.on) {
                return Err("Choose medium.paper or controls.texture_strength.".into());
            }
            if strength == 0. {
                preset.texture = None;
                preset.unset(param::TEXTURE_STRENGTH);
            } else if self.paper != native.paper {
                preset.set(param::TEXTURE_STRENGTH, strength);
            }
        }
        if self.edge == Some(false) {
            preset.extra.retain(|(name, _)| name != field::WATERCOLOR);
            preset.unset(key::WATERCOLOR_POOLING);
        } else if let Some(amount) = self.pooling
            && self.pooling != native.pooling
        {
            preset.set(key::WATERCOLOR_POOLING, amount);
        }
        if let Some(space) = self.mixing
            && self.mixing != native.mixing
        {
            space.write(preset);
        }
        Ok(())
    }
}
