//! The same shade settings that drive the native dialog, applied to a
//! named raster. Deliberately independent of the user's layer selection.
use super::*;
use sue_core::EntityId;
use sue_paint::ramp::{Look, MAX_STEPS, MAX_TURN, ShadingRamp, Start};
use sue_paint::shading::{Settings, layer};

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

fn color(value: &Json) -> Result<[u8; 3], String> {
    value
        .as_str()
        .filter(|text| text.len() == 7 && text.starts_with('#'))
        .and_then(sue_paint::color::parse_hex)
        .ok_or_else(|| "Use #RRGGBB.".to_owned())
}

/// A named look, or `light`, `turn` and `depth` over the look `from` or
/// the named one in `start`.
fn look(value: &Json, from: Look) -> Result<Look, String> {
    let named = |value: &Json| {
        value.as_str().and_then(Start::from_key).ok_or_else(|| {
            let keys = Start::ALL.map(Start::key).join(", ");
            format!("Choose a ramp from {keys}, or give light, turn and depth.")
        })
    };
    let Some(fields) = value.as_object() else {
        return Ok(named(value)?.look());
    };
    let mut look = match fields.get("start") {
        Some(start) => named(start)?.look(),
        None => from,
    };
    for (key, value) in fields {
        let (place, min, max) = match key.as_str() {
            "start" => continue,
            "light" => (&mut look.light, -1.0, 1.0),
            "turn" => (&mut look.turn, 0.0, MAX_TURN),
            "depth" => (&mut look.depth, 0.0, 1.0),
            _ => {
                return Err(format!(
                    "A ramp has light, turn, depth and start, not {key}."
                ));
            }
        };
        *place = value
            .as_f64()
            .map(|n| n as f32)
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("Choose {key} between {min} and {max}."))?;
    }
    Ok(look)
}

fn shown(look: Look) -> Json {
    // An f32 as it reads, not with the digits a wider number adds.
    let short = |n: f32| n.to_string().parse::<f64>().unwrap_or_default();
    json!({"light":short(look.light),"turn":short(look.turn),"depth":short(look.depth),
        "start":Start::of(look).map(Start::key)})
}

/// The colors to shade `color` with, from light to dark. Nothing changes.
pub(super) fn ramp(a: &Json) -> Answer {
    let base = color(&a["color"]).map_err(|_| "Give the base color as #RRGGBB.")?;
    let steps = match a.get("steps") {
        None => 0,
        Some(value) => value
            .as_u64()
            .filter(|n| *n != 1 && *n <= u64::from(MAX_STEPS))
            .ok_or("Choose 2 to 8 steps, or 0 for a smooth ramp.")? as u8,
    };
    let look = a
        .get("ramp")
        .map_or(Ok(Look::default()), |value| look(value, Look::default()))?;
    // The names are part of the protocol, so they stay English.
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let ramp = ShadingRamp { base, look, steps };
    let colors: Vec<Json> = ramp
        .tones()
        .into_iter()
        .map(|tone| json!({"name":tone.name.to_lowercase(),"color":hex(tone.rgb)}))
        .collect();
    Ok(json!({"base":hex(base),"ramp":shown(look),"steps":steps,"colors":colors}))
}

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
    // One shadow color, or a ramp of each flat color's own. Asking for
    // the other one starts at the strength that suits it.
    let was = settings.ramp;
    match (a.get("color"), a.get("ramp")) {
        (Some(_), Some(_)) => {
            return Err("Use either color or ramp for the shadow.".into());
        }
        (Some(value), None) => {
            settings.color = color(value)?;
            settings.ramp = None;
        }
        (None, Some(value)) => settings.ramp = Some(look(value, was.unwrap_or_default())?),
        (None, None) => {}
    }
    if settings.ramp.is_some() != was.is_some() && a.get("strength").is_none() {
        settings.strength = if settings.ramp.is_some() {
            1.
        } else {
            Settings::default().strength
        };
    }
    Ok(settings)
}

pub(super) fn lighting(settings: Settings) -> Json {
    let mut row = json!({"angle":settings.angle,"elevation":settings.elevation,
        "reach":settings.reach,"detail":settings.detail,"strength":settings.strength,
        "bands":settings.bands,"regions":settings.regions});
    match settings.ramp {
        Some(look) => row["ramp"] = shown(look),
        None => row["color"] = hex(settings.color).into(),
    }
    row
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
            json!({"layer":shadow.to_string(),"source":base.to_string(),"blend":settings.blend().name(),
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

    #[test]
    fn ramps_take_a_name_or_values_and_say_what_is_wrong() {
        let read = |args: Json, old: Option<Settings>| options(&args, [100, 200], old);
        let skin = read(json!({"ramp":"skin"}), None).unwrap();
        assert_eq!(skin.ramp, Some(Start::Skin.look()));
        assert_eq!(skin.strength, 1.);
        // Later values change only what they name.
        let bent = read(json!({"ramp":{"turn":60},"strength":0.5}), Some(skin)).unwrap();
        let look = Look {
            turn: 60.,
            ..Start::Skin.look()
        };
        assert_eq!((bent.ramp, bent.strength), (Some(look), 0.5));
        assert_eq!(
            lighting(bent)["ramp"],
            json!({"light":0.4,"turn":60.0,"depth":0.4,"start":null})
        );
        assert!(lighting(bent).get("color").is_none());
        // A color goes back to one shadow color at its own strength.
        let one = read(json!({"color":"#8B4477"}), Some(skin)).unwrap();
        assert_eq!(
            (one.ramp, one.strength),
            (None, Settings::default().strength)
        );
        assert_eq!(lighting(one)["color"], "#8B4477");
        for (args, words) in [
            (
                json!({"ramp":"skin","color":"#8B4477"}),
                "either color or ramp",
            ),
            (json!({"ramp":"glass"}), "Choose a ramp from skin, hair"),
            (json!({"ramp":4}), "Choose a ramp from skin, hair"),
            (
                json!({"ramp":{"light":2}}),
                "Choose light between -1 and 1.",
            ),
            (
                json!({"ramp":{"turn":"far"}}),
                "Choose turn between 0 and 90.",
            ),
            (json!({"ramp":{"hue":2}}), "not hue"),
        ] {
            let error = read(args, None).err().unwrap();
            assert!(error.contains(words), "{error}");
        }
    }

    #[test]
    fn shading_two_flats_by_ramp_and_reading_a_ramp() {
        use sue_paint::doc;
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        // The colors alone need no picture.
        let ask = json!({"action":"ramp","color":"#F5CBA7","ramp":"skin","steps":3});
        let tones = s.execute("sue_canvas", &ask).unwrap();
        assert_eq!(tones["colors"][0]["name"], "highlight");
        assert_eq!(tones["colors"][1], json!({"name":"base","color":"#F5CBA7"}));
        assert_eq!(tones["colors"][2]["name"], "shadow");
        assert_eq!(tones["ramp"]["start"], "skin");
        for args in [
            json!({"action":"ramp"}),
            json!({"action":"ramp","color":"skin"}),
            json!({"action":"ramp","color":"#F5CBA7","steps":1}),
        ] {
            assert!(s.execute("sue_canvas", &args).is_err());
        }

        let new = json!({"action":"new","width":64,"height":32,"transparent":true});
        let layer = s.execute("sue_canvas", &new).unwrap()["layer"].clone();
        let id: EntityId = layer.as_str().unwrap().parse().unwrap();
        let flats = [[245, 203, 167, 255], [96, 160, 60, 255]];
        let arena = &mut s.runtime.engine.world.arena;
        let pixels = doc::raster_mut(arena, id).unwrap().bytes_mut().unwrap();
        for (at, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (at % 64, at / 64);
            if (4..60).contains(&x) && (4..28).contains(&y) {
                *pixel = flats[x / 32];
            }
        }
        let before = s.runtime.revision();
        s.execute("sue_canvas", &ask).unwrap();
        assert_eq!(
            s.runtime.revision(),
            before,
            "reading a ramp changes nothing"
        );
        let depth = s.runtime.engine.history.depth();
        let light = json!({"action":"shade","layer":layer,"angle":180,"elevation":20,
            "reach":12,"bands":2,"ramp":"skin"});
        let made = s.execute("sue_canvas", &light).unwrap();
        assert_eq!(made["blend"], "normal");
        assert_eq!(made["settings"]["ramp"]["start"], "skin");
        assert_eq!(s.runtime.engine.history.depth(), depth + 1);
        let shadow: EntityId = made["layer"].as_str().unwrap().parse().unwrap();
        let tile = doc::raster(&s.runtime.engine.world.arena, shadow).unwrap();
        for flat in flats {
            let [r, g, b, _] = flat;
            let ramp = ShadingRamp::new([r, g, b], Start::Skin.look());
            let [r, g, b] = ramp.at(0.0);
            let deepest = [r, g, b, 255];
            let pixels = tile.bytes().unwrap().as_chunks::<4>().0;
            assert!(pixels.contains(&deepest), "the deepest shadow of {flat:?}");
        }
        // The state reports it, and one color takes it back.
        let state = s.execute("sue_state", &json!({})).unwrap();
        assert!(state.to_string().contains("\"start\":\"skin\""));
        let back = json!({"action":"shade","layer":shadow.to_string(),"color":"#655489"});
        let back = s.execute("sue_canvas", &back).unwrap();
        assert_eq!(
            (&back["blend"], &back["updated"]),
            (&json!("multiply"), &json!(true))
        );
    }
}
