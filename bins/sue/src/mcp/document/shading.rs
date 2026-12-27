//! The same shade settings that drive the native dialog, applied to a
//! named raster. Deliberately independent of the user's layer selection.
use super::*;
use sue_core::EntityId;
use sue_paint::shading::{Settings, layer};

fn options(a: &Json, size: [u32; 2], base: Option<Settings>) -> Result<Settings, String> {
    let mut settings = base.unwrap_or_default();
    let number = |key: &str, default: f32, min: f32, max: f32| {
        let Some(value) = a.get(key) else {
            return Ok(default);
        };
        value
            .as_f64()
            .filter(|n| (f64::from(min)..=f64::from(max)).contains(n))
            .map(|n| n as f32)
            .ok_or_else(|| format!("Choose {key} between {min} and {max}."))
    };
    settings.angle = number("angle", settings.angle, 0., 360.)?;
    settings.elevation = number("elevation", settings.elevation, 0., 90.)?;
    let reach = (size[0].min(size[1]) as f32 / 12.).round().clamp(4., 384.);
    settings.reach = number("reach", base.map_or(reach, |old| old.reach), 1., 2048.)?;
    settings.strength = number("strength", settings.strength, 0., 1.)?;
    settings.detail = number("detail", settings.detail, 0., 1.)?;
    if let Some(value) = a.get("bands") {
        settings.bands = value
            .as_u64()
            .filter(|n| *n <= 8)
            .ok_or("Expected zero to eight shadow steps.")? as u8;
    }
    if let Some(value) = a.get("regions") {
        settings.regions = value.as_bool().ok_or("Expected a regions flag.")?;
    }
    if let Some(value) = a.get("color") {
        let text = value
            .as_str()
            .and_then(|s| s.strip_prefix('#'))
            .filter(|s| s.len() == 6 && s.is_ascii())
            .ok_or("Use #RRGGBB.")?;
        for (i, c) in settings.color.iter_mut().enumerate() {
            *c = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| "Use #RRGGBB.")?;
        }
    }
    Ok(settings)
}

pub(super) fn lighting(settings: Settings) -> Json {
    let [r, g, b] = settings.color;
    json!({"angle":settings.angle,"elevation":settings.elevation,"reach":settings.reach,
        "detail":settings.detail,"strength":settings.strength,"bands":settings.bands,
        "color":format!("#{r:02X}{g:02X}{b:02X}"),"regions":settings.regions})
}

fn ids(a: &Json) -> Result<(EntityId, Vec<EntityId>), String> {
    let parse = |v: &Json| {
        v.as_str()
            .and_then(|s| s.parse::<EntityId>().ok())
            .ok_or("Supply a layer UUID.".to_owned())
    };
    let mut picked = Vec::new();
    if let Some(values) = a.get("layers") {
        let list = values
            .as_array()
            .filter(|items| (2..=128).contains(&items.len()))
            .ok_or("Choose 2 to 128 neighboring flat layers.")?;
        if a.get("layer").is_some() {
            return Err("Use either layer or layers for shading.".into());
        }
        for value in list {
            let id = parse(value)?;
            if picked.contains(&id) {
                return Err("Choose each flat only once.".into());
            }
            picked.push(id);
        }
        return Ok((picked[0], picked));
    }
    Ok((parse(&a["layer"])?, picked))
}

impl Session {
    pub(super) fn shade(&mut self, a: &Json) -> Answer {
        let picture = self.active_picture()?;
        let (source, picked) = ids(a)?;
        let arena = &self.runtime.engine.world.arena;
        if std::iter::once(&source)
            .chain(&picked)
            .any(|&id| sue_model::picture::picture_of(arena, id) != Some(picture))
        {
            return Err("Layer is outside the current picture.".into());
        }
        let plan = layer::prepare_picked(arena, picture, source, &picked, None)?;
        let settings = options(a, plan.size(), plan.settings())?;
        let keep = a.get("keep_previous").map_or(Ok(false), |v| {
            v.as_bool().ok_or("Expected a keep_previous flag.")
        })?;
        if plan.edited() && !keep {
            return Err("This shadow contains artist edits. Use keep_previous to preserve those edits in a hidden layer.".into());
        }
        let previous = plan.shadow();
        let result = plan.generate(settings)?;
        let (edit, shadow) = plan.apply(arena, result, keep)?;
        self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
        self.frames(3);
        let base = self
            .runtime
            .engine
            .world
            .arena
            .get_by_id(shadow)
            .ok()
            .and_then(layer::link)
            .map_or(source, |(id, _)| id);
        Ok(
            json!({"layer":shadow.to_string(),"source":base.to_string(),"blend":"multiply",
            "reach":settings.reach,"settings":lighting(settings),
            "updated":previous==Some(shadow),"kept":previous.filter(|&old|old!=shadow).map(|id|id.to_string())}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shade_parameters_reject_out_of_range_requests_before_rendering() {
        let ok = options(
            &json!({"color":"#8B4477","elevation":20,"bands":0}),
            [960, 720],
            None,
        )
        .unwrap();
        assert_eq!(ok.color, [139, 68, 119]);
        assert_eq!(ok.reach, 60.);
        for args in [
            json!({"color":"#zzff11"}),
            json!({"angle":-12}),
            json!({"bands":2.5}),
            json!({"strength":2}),
            json!({"elevation":95}),
        ] {
            assert!(options(&args, [100, 200], None).is_err());
        }
    }
}
