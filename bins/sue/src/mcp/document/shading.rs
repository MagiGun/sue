//! The same shade settings that drive the native dialog, applied to a
//! named raster. Deliberately independent of the user's layer selection.
use super::*;
use sue_core::EntityId;
use sue_paint::shading::{Settings, layer};

fn options(a: &Json, size: [u32; 2]) -> Result<Settings, String> {
    let mut settings = Settings::default();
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
    settings.reach = number("reach", reach, 1., 2048.)?;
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

impl Session {
    pub(super) fn shade(&mut self, a: &Json) -> Answer {
        let picture = self.picture()?;
        let source = a["layer"]
            .as_str()
            .and_then(|s| s.parse::<EntityId>().ok())
            .ok_or("Supply a layer UUID.")?;
        let arena = &self.runtime.engine.world.arena;
        if sue_model::picture::picture_of(arena, source) != Some(picture) {
            return Err("Layer is outside the current picture.".into());
        }
        let plan = layer::prepare(arena, picture, source, None)?;
        let settings = options(a, plan.size())?;
        let result = plan.render(settings)?;
        let (edit, shadow) = plan.insert(arena, result)?;
        self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
        self.frames(3);
        Ok(
            json!({"layer":shadow.to_string(),"source":source.to_string(),"blend":"multiply","reach":settings.reach}),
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
            assert!(options(&args, [100, 200]).is_err());
        }
    }
}
