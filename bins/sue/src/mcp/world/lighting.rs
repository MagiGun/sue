//! The light belongs to the World camera. A preview substitutes a single
//! frame's settings in the shot, without creating properties or tracks.
use super::super::light::{self as local, Sample};
use super::*;
use motion::Ease;
use world::lighting::{self as sun, Light};

mod input;
mod proof;
#[cfg(test)]
mod tests;
pub(super) use input::extend_schema;

const NAMES: [&str; 10] = [
    "angle",
    "elevation",
    "intensity",
    "ambient",
    "follow",
    "opacity",
    "softness",
    "tint.red",
    "tint.green",
    "tint.blue",
];

pub(super) fn handles(action: &str) -> bool {
    matches!(
        action,
        "light"
            | "preview_light"
            | "set_light"
            | "key_light"
            | "reset_light"
            | "ease_light"
            | "remove_light_key"
    )
}

fn values(light: Light) -> Value {
    json!({
        "enabled":light.enabled,"angle":light.angle,"elevation":light.elevation,
        "intensity":light.intensity,"ambient":light.ambient,"follow":light.follow,
        "opacity":light.opacity,"softness":light.softness,"tint":light.tint
    })
}

fn at(arena: &Arena, camera: &Entity, time: Option<Time>) -> Light {
    time.and_then(|t| sun::at(arena, camera.id(), t))
        .unwrap_or_else(|| Light::of(camera))
}

pub(super) fn summary(arena: &Arena, camera: &Entity, time: Option<Time>, reply: &mut Value) {
    reply["lighting"] = values(at(arena, camera, time));
    reply["light_keyed"] = sun::keyed(camera).into();
    reply["light_at_key"] = time.is_some_and(|t| sun::has_key(camera, t)).into();
}

fn resolved(light: Light, yaw: f32, reply: &mut Value) {
    reply["lighting"] = values(light);
    reply["camera_yaw"] = json!(yaw);
    reply["azimuth"] = json!(light.azimuth(yaw));
    reply["direction"] = json!(light.direction(yaw));
    reply["shadow_strength"] = json!(light.strength());
}

fn writable(arena: &Arena, pic: EntityId, camera: EntityId) -> bool {
    arena.get_by_id(pic).is_ok_and(|p| !picture::is_locked(p))
        && local::path(arena, pic, camera)
        && editable(arena, pic, camera)
        && sun::editable(arena, camera)
}

pub(super) fn describe(
    arena: &Arena,
    pic: EntityId,
    camera: &Entity,
    sample: Sample,
    offset: usize,
    reply: &mut Value,
) -> (Light, f32) {
    let time = sample.rate.map(|_| sample.time);
    let view = time
        .and_then(|t| motion::camera_at(arena, camera.id(), t))
        .unwrap_or_else(|| View3D::of(camera));
    let can_edit = writable(arena, pic, camera.id());
    let paused = motion::keyframes_paused(camera);
    let keyed = sun::keyed(camera);
    reply["picture"] = json!(pic.to_string());
    reply["canvas_size"] = json!(arena.get_by_id(pic).ok().and_then(picture::size));
    reply["frames"] = sample.length.into();
    reply["fps"] = json!(sample.rate.map(|r| r.as_f64()));
    reply["editable"] = can_edit.into();
    reply["static_editable"] = (can_edit && !keyed).into();
    reply["key_editable"] = (can_edit && !paused && sample.rate.is_some()).into();
    reply["paused"] = paused.into();
    reply["keyed"] = keyed.into();
    reply["active"] = (time.is_some() && sun::active(camera)).into();
    reply["at_key"] = time.is_some_and(|t| sun::has_key(camera, t)).into();
    reply["ease"] = json!(time.and_then(|t| sun::ease_at(camera, t)).map(Ease::name));
    reply["stored"] = values(Light::of(camera));
    let current = at(arena, camera, time);
    resolved(current, view.yaw, reply);
    local::channel_keys(camera, sample, offset, NAMES, sun::CHANNELS, reply);
    (current, view.yaw)
}

fn edit(
    arena: &Arena,
    camera: &Entity,
    sample: Sample,
    args: &Value,
) -> Result<Option<Edit>, String> {
    let id = camera.id();
    let action = args["action"]
        .as_str()
        .ok_or("Choose a World lighting action.")?;
    if action == "set_light" {
        let stored = Light::of(camera);
        let fields = &args["lighting"];
        let next = input::controls(stored, fields)?;
        let switch =
            fields.get("enabled").is_some() && fields.as_object().is_some_and(|obj| obj.len() == 1);
        if !switch && sun::keyed(camera) {
            return Err("Use key_light to edit animated settings. set_light accepts enabled alone while keys exist.".into());
        }
        if next == stored {
            return Ok(None);
        }
        return if switch {
            sun::set_enabled(arena, id, next.enabled).map(Some)
        } else {
            sun::set(arena, id, &next).map(Some)
        };
    }
    if sample.rate.is_none() || args.get("frame").is_none() {
        return Err("Choose a frame on an existing timeline for a World light key.".into());
    }
    if motion::keyframes_paused(camera) {
        return Err("Enable the camera's paused keyframes before changing light keys.".into());
    }
    let time = sample.time;
    let replace = match args.get("replace") {
        Some(raw) => raw.as_bool().ok_or("Use true or false for replace.")?,
        None => false,
    };
    let ease = args["ease"].as_str().and_then(Ease::from_name);
    if action == "remove_light_key" {
        return sun::remove(arena, id, time).map(Some);
    }
    if action == "ease_light" {
        let ease = ease.ok_or("Choose hold, linear or smooth for ease_light.")?;
        local::confirm_handles(camera, &sun::CHANNELS, time, replace)?;
        return sun::set_ease(arena, id, time, ease).map(Some);
    }
    let mode = local::key_ease(
        sun::has_key(camera, time),
        replace,
        sun::ease_at(camera, time),
        ease,
        "ease_light",
    )?;
    if action == "reset_light" {
        return sun::reset(arena, id, time, mode).map(Some);
    }
    let mut light = at(arena, camera, Some(time));
    if let Some(settings) = args.get("lighting") {
        light = input::controls(light, settings)?;
    }
    sun::key(arena, id, time, &light, mode).map(Some)
}

pub(super) fn plan(
    arena: &Arena,
    pic: EntityId,
    camera: &Entity,
    args: &Value,
    mut reply: Value,
) -> Result<(Option<Edit>, Value), String> {
    if !local::path(arena, pic, camera.id()) {
        return Err("Check the World camera's picture and parent folders.".into());
    }
    let sample = Sample::read(arena, pic, args)?;
    reply["action"] = args["action"].clone();
    if !read_only(&args["action"]) {
        if !writable(arena, pic, camera.id()) {
            return Err("The camera, its parent, picture or timeline row is protected.".into());
        }
        if let Some(change) = edit(arena, camera, sample, args)? {
            return Ok((Some(change), reply));
        }
    }
    let offset = match args.get("offset") {
        Some(raw) => raw
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("Use a nonnegative key offset.")?,
        None => 0,
    };
    let (current, yaw) = describe(arena, pic, camera, sample, offset, &mut reply);
    if args.get("member").is_some() {
        select_member(arena, pic, camera.id(), args, &mut reply)?;
    }
    if args["action"] == "preview_light" {
        let light = match args.get("lighting") {
            Some(fields) => input::controls(current, fields)?,
            None => current,
        };
        reply["current"] = values(current);
        if !yaw.is_finite() {
            return Err("Invalid camera angle.".into());
        }
        resolved(light, yaw, &mut reply);
        proof::render(arena, pic, camera, sample.frame, light, args, &mut reply)?;
    }
    Ok((None, reply))
}

// Only the direct member stores these settings. A source layer or cel
// can address the root, but cannot bypass a lock on either layer.
pub(super) fn shadow_editable(arena: &Arena, pic: EntityId, root: EntityId) -> bool {
    local::path(arena, pic, root) && editable(arena, pic, root) && sun::member_editable(arena, root)
}

fn select_member(
    arena: &Arena,
    pic: EntityId,
    camera: EntityId,
    args: &Value,
    reply: &mut Value,
) -> Result<(EntityId, bool), String> {
    let selected = id(args, "member")?;
    let root = world::member(arena, selected);
    if world::owner(arena, selected) != Some(camera)
        || world::owner(arena, root) != Some(camera)
        || !local::path(arena, pic, selected)
        || !local::path(arena, pic, root)
    {
        return Err("Choose a member of this World camera or one of its source layers.".into());
    }
    let allowed = writable(arena, pic, camera)
        && editable(arena, pic, selected)
        && shadow_editable(arena, pic, root);
    if selected != root {
        reply["requested_layer"] = json!(selected.to_string());
    }
    reply["member"] = json!(root.to_string());
    reply["shadows_editable"] = allowed.into();
    reply["casts"] = sun::casts(arena, root).into();
    reply["receives"] = sun::receives(arena, root).into();
    Ok((root, allowed))
}

pub(super) fn set_shadows(
    arena: &Arena,
    pic: EntityId,
    camera: EntityId,
    args: &Value,
    mut reply: Value,
) -> Result<(Option<Edit>, Value), String> {
    let (root, allowed) = select_member(arena, pic, camera, args, &mut reply)?;
    if !allowed {
        return Err("The requested source, World member or camera is protected.".into());
    }
    if args.get("casts").is_none() && args.get("receives").is_none() {
        return Err("Choose casts, receives or both.".into());
    }
    let setting = |key: &str, old: bool| match args.get(key) {
        Some(value) => value
            .as_bool()
            .ok_or_else(|| format!("Use true or false for {key}.")),
        None => Ok(old),
    };
    let old_casts = sun::casts(arena, root);
    let old_receives = sun::receives(arena, root);
    let casts = setting("casts", old_casts)?;
    let receives = setting("receives", old_receives)?;
    let mut edit = (casts != old_casts)
        .then(|| sun::set_casts(arena, root, casts))
        .transpose()?;
    if receives != old_receives {
        let next = sun::set_receives(arena, root, receives)?;
        edit = Some(match edit {
            Some(previous) => previous.then(next),
            None => next,
        });
    }
    reply["action"] = "set_shadows".into();
    reply["casts"] = casts.into();
    reply["receives"] = receives.into();
    Ok((edit, reply))
}
