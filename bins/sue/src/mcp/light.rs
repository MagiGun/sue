//! Numeric light and fog keys on the model itself, including inside a
//! World shot. The layer's movement can hold while its light keeps moving.
use super::{Answer, Json, Tool, document::picture_frame, err, json, tool};
use std::collections::BTreeSet;
use sue_core::{Arena, CHILD, Entity, EntityId, Rate, Time};
use sue_model::Animation;
use sue_paint::{
    anim::{
        self,
        motion::{self, Ease, graph, light},
    },
    doc::{self, Edit},
    three::{self, View3D, world},
};
use sue_wm::{AppletContext, ArenaEdit};

#[cfg(test)]
mod tests;

const PAGE: usize = 64;
const CONTROLS: [(&str, f64, f64, &str); 6] = [
    ("light", -180., 180., "Azimuth in degrees around the model."),
    (
        "light_height",
        -89.,
        89.,
        "Elevation in degrees above the ground.",
    ),
    ("intensity", 0., 2., "Direct light strength."),
    ("ambient", 0., 1., "Light on unlit surfaces."),
    ("fog", 0., 1., "Fog thickness at the base."),
    (
        "fog_height",
        0.,
        1.,
        "Fog height as a fraction of the model's height.",
    ),
];

pub(super) fn tool_spec() -> Tool {
    let mut properties = json!({
        "action":{"enum":["list","inspect","key","reset","remove","set_ease"]},
        "layer":{"type":"string","format":"uuid","description":"Model layer from list, or model member from sue_world. Required except for list."},
        "frame":{"type":"integer","minimum":0,"maximum":99999,"description":"Zero-based project frame. Reading defaults to zero. Every edit needs an exact frame and an existing timeline."},
        "ease":{"enum":["hold","linear","smooth"],"description":"New keys default to smooth. Use set_ease to change outgoing interpolation."},
        "replace":{"type":"boolean","description":"Required true for key or reset over any light key, and for set_ease over manual handles."},
        "offset":{"type":"integer","minimum":0,"description":"Continue list (models) or inspect (key_frames) using next_offset."}
    });
    for (name, lo, hi, help) in CONTROLS {
        properties[name] = json!({"type":"number","minimum":lo,"maximum":hi,"description":help});
    }
    tool(
        "sue_light",
        concat!(
            "List 3D models or inspect their own sampled lighting and key frames. When shared_lighting is true, inspect the camera with sue_world action light. ",
            "Key all six light and fog controls on one model, even during a held pose. Omitted controls keep their sampled values. ",
            "A first key after zero anchors stored lighting at zero. Reset inserts a key with the model's stored lighting. ",
            "Replacement keeps existing interpolation and manual handles. Remove deletes only the light keys at this frame. ",
            "One undo step per edit. Check the rendered shot with sue_preview."
        ),
        properties,
        &["action"],
        |s, a| s.on_picture(a, run),
    )
}

fn action(args: &Json) -> Result<&str, String> {
    let action = args["action"].as_str().ok_or("Choose a light action.")?;
    let allowed = match action {
        "list" => "frame offset",
        "inspect" => "layer frame offset",
        "key" | "reset" | "set_ease" => "layer frame ease replace",
        "remove" => "layer frame",
        _ => return Err("Unknown light action.".into()),
    };
    for key in args.as_object().ok_or("Expected an object.")?.keys() {
        if key != "action"
            && !allowed.split_whitespace().any(|name| name == key.as_str())
            && !(action == "key" && CONTROLS.iter().any(|field| field.0 == key.as_str()))
        {
            return Err(format!("Unexpected {key} for {action}."));
        }
    }
    Ok(action)
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub(super) frame: u32,
    pub(super) time: Time,
    pub(super) rate: Option<Rate>,
    pub(super) length: u32,
}

impl Sample {
    pub(super) fn read(arena: &Arena, picture: EntityId, args: &Json) -> Result<Self, String> {
        let frame = picture_frame(arena, picture, args, 0)?;
        let rate = anim::timeline(arena, picture).map(|seq| seq.rate);
        if rate.is_some_and(|r| !(0.01..=10_000.).contains(&r.as_f64())) {
            return Err("This timeline rate is outside the supported motion range.".into());
        }
        let time = rate.map_or(Time::ZERO, |r| Time::from_frames(i64::from(frame), r));
        if rate.is_some_and(|r| anim::frame_index(time, r) != i64::from(frame)) {
            return Err("This frame does not have an exact time on the active timeline.".into());
        }
        Ok(Self {
            frame,
            time,
            rate,
            length: rate.map_or(1, |_| anim::length(arena, picture)),
        })
    }

    fn view(self, arena: &Arena, entity: &Entity) -> View3D {
        self.rate
            .and_then(|_| light::view_at(arena, entity.id(), self.time))
            .unwrap_or_else(|| View3D::of(entity))
    }
}

fn model(arena: &Arena, layer: EntityId) -> bool {
    three::is_3d(arena, layer)
        && !world::is_world(arena, layer)
        && three::model_of(arena, layer).is_some()
}

pub(super) fn path(arena: &Arena, picture: EntityId, mut id: EntityId) -> bool {
    for _ in 0..=32 {
        if arena.relations().sources(id, CHILD) != [picture] {
            return false;
        }
        match arena.relations().sources(id, doc::MEMBER).as_slice() {
            [] => return true,
            [parent] if doc::is_folder(arena, *parent) => id = *parent,
            _ => return false,
        }
    }
    false
}

fn issue(
    arena: &Arena,
    picture: EntityId,
    entity: &Entity,
    sample: Sample,
) -> Option<&'static str> {
    let layer = entity.id();
    if sample.rate.is_none() {
        Some("Create a timeline with sue_canvas before editing lights.")
    } else if !path(arena, picture, layer)
        || world::owner(arena, layer).is_some_and(|id| !path(arena, picture, id))
    {
        Some("Check the model and World camera's picture and parent folders.")
    } else if !light::editable(arena, layer) {
        Some(
            "Check locks and visibility on the model, its folders, World camera and timeline rows.",
        )
    } else if motion::keyframes_paused(entity) {
        Some("This layer has paused keys. Enable its keyframes in Paint before editing lighting.")
    } else {
        None
    }
}

fn values(view: View3D) -> Json {
    json!({"light":view.light,"light_height":view.light_height,
        "intensity":view.intensity,"ambient":view.ambient,"fog":view.fog,"fog_height":view.fog_height})
}

fn describe(arena: &Arena, picture: EntityId, entity: &Entity, sample: Sample) -> Json {
    let layer = entity.id();
    let view = sample.view(arena, entity);
    let reason = issue(arena, picture, entity, sample);
    let camera = world::owner(arena, layer);
    let shared = camera
        .and_then(|id| arena.get_by_id(id).ok())
        .is_some_and(|owner| world::lighting::Light::of(owner).enabled);
    json!({
        "layer":layer.to_string(), "name":entity.name().chars().take(128).collect::<String>(),
        "world_camera":camera.map(|id|id.to_string()),"shared_lighting":shared,
        "values":values(view), "follow_light":view.follow_light, "shadows":view.shadows, "floor":view.floor,
        "keyed":light::keyed(entity), "active":sample.rate.is_some() && light::active(entity),
        "at_key":sample.rate.is_some() && light::has_key(entity, sample.time),
        "ease":sample.rate.and_then(|_| light::ease_at(entity, sample.time)).map(Ease::name),
        "editable":reason.is_none(),"reason":reason
    })
}

// A mixed or partial key can come from the graph. Count only exactly
// addressable key times, never round a key from another take onto this one.
pub(super) fn channel_keys<const N: usize>(
    entity: &Entity,
    sample: Sample,
    offset: usize,
    names: [&str; N],
    channels: [&str; N],
    reply: &mut Json,
) {
    let mut frames = BTreeSet::new();
    let mut outside = 0usize;
    let mut fields = Vec::new();
    let mut manual = Vec::new();
    if let Some(animation) = entity.ext::<Animation>() {
        for (field, channel) in names.into_iter().zip(channels) {
            let Some(curve) = animation.channel(channel) else {
                continue;
            };
            for key in curve.keys() {
                if let Some(rate) = sample.rate
                    && let Ok(frame) = u32::try_from(anim::frame_index(key.time, rate))
                    && frame < sample.length
                    && Time::from_frames(i64::from(frame), rate) == key.time
                {
                    frames.insert(frame);
                    if frame == sample.frame {
                        fields.push(field);
                        if graph::manual(entity, channel, key.time) {
                            manual.push(field);
                        }
                    }
                } else {
                    outside += 1;
                }
            }
        }
    }
    let count = frames.len();
    let next = offset.saturating_add(PAGE);
    reply["key_count"] = count.into();
    reply["key_frames"] = json!(
        frames
            .into_iter()
            .skip(offset)
            .take(PAGE)
            .collect::<Vec<_>>()
    );
    reply["next_offset"] = json!((next < count).then_some(next));
    reply["off_grid_channel_keys"] = outside.into();
    reply["keyed_fields"] = json!(fields);
    reply["manual_fields"] = json!(manual);
}

pub(super) fn confirm_handles(
    entity: &Entity,
    channels: &[&str],
    time: Time,
    replace: bool,
) -> Result<(), String> {
    if !replace
        && channels
            .iter()
            .any(|name| graph::manual(entity, name, time))
    {
        return Err(
            "This would reset manual light handles. Inspect and send replace true to confirm."
                .into(),
        );
    }
    Ok(())
}

// Writing values never changes the interpolation on an existing light key.
// Report a stale replace flag even when the caller omitted if_revision.
pub(super) fn key_ease(
    existing: bool,
    replace: bool,
    current: Option<Ease>,
    ease: Option<Ease>,
    action: &str,
) -> Result<Ease, String> {
    if existing != replace {
        return Err(if existing {
            "This frame already has light keys. Inspect and send replace true to overwrite their values."
        } else {
            "No light key to replace at this frame. Omit replace to add a key."
        }.into());
    }
    if existing && ease.is_some() && ease != current {
        return Err(format!(
            "Replacement keeps outgoing interpolation. Omit ease and use {action} to change it."
        ));
    }
    Ok(ease.or(current).unwrap_or(Ease::Smooth))
}
fn edit(
    arena: &Arena,
    entity: &Entity,
    sample: Sample,
    action: &str,
    args: &Json,
) -> Result<Edit, String> {
    let layer = entity.id();
    let time = sample.time;
    let replace = args["replace"].as_bool().unwrap_or(false);
    let ease = args["ease"].as_str().and_then(Ease::from_name);
    if action == "remove" {
        return light::remove(arena, layer, time);
    }
    if action == "set_ease" {
        let ease = ease.ok_or("Choose hold, linear or smooth for set_ease.")?;
        confirm_handles(entity, &light::CHANNELS, time, replace)?;
        return light::set_ease(arena, layer, time, ease);
    }
    let existing = light::has_key(entity, time);
    let ease = key_ease(
        existing,
        replace,
        light::ease_at(entity, time),
        ease,
        "set_ease",
    )?;
    if action == "reset" {
        return light::reset(arena, layer, time, ease);
    }
    let mut view = sample.view(arena, entity);
    let targets = [
        &mut view.light,
        &mut view.light_height,
        &mut view.intensity,
        &mut view.ambient,
        &mut view.fog,
        &mut view.fog_height,
    ];
    for ((name, low, high, _), field) in CONTROLS.into_iter().zip(targets) {
        if let Some(value) = args.get(name) {
            *field = value
                .as_f64()
                .filter(|x| x.is_finite() && (low..=high).contains(x))
                .ok_or_else(|| format!("Use {name} from {low} through {high}."))?
                as f32;
        }
    }
    light::key(arena, layer, time, &view, ease)
}

fn run(cx: &mut AppletContext<'_>, picture: EntityId, args: &Json) -> Answer {
    let action = action(args)?;
    let arena = cx.arena();
    let sample = Sample::read(arena, picture, args)?;
    let offset =
        usize::try_from(args["offset"].as_u64().unwrap_or(0)).map_err(|_| "Invalid offset.")?;
    let mut reply = json!({"picture":picture.to_string(),"action":action,"frame":sample.frame,
        "frames":sample.length, "fps":sample.rate.map(|r| r.as_f64())});
    if action == "list" {
        let layers = three::scene::layers(arena, picture);
        let mut models = layers
            .into_iter()
            .filter(|&id| !world::is_world(arena, id))
            .skip(offset);
        let page: Vec<_> = models
            .by_ref()
            .take(PAGE)
            .filter_map(|id| arena.get_by_id(id).ok())
            .map(|entity| describe(arena, picture, entity, sample))
            .collect();
        reply["next_offset"] = json!(models.next().map(|_| offset.saturating_add(PAGE)));
        reply["models"] = Json::Array(page);
        return Ok(reply);
    }
    let layer = args["layer"]
        .as_str()
        .and_then(|s| {
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .filter(|&id| model(arena, id) && arena.relations().sources(id, CHILD) == [picture])
        .ok_or(
            "Use a model layer UUID from sue_light list. In World Space, choose a model member.",
        )?;
    let entity = arena.get_by_id(layer).map_err(err)?;
    if action == "inspect" {
        channel_keys(
            entity,
            sample,
            offset,
            CONTROLS.map(|c| c.0),
            light::CHANNELS,
            &mut reply,
        );
        reply["stored"] = values(View3D::of(entity));
        if let Some(rate) = sample.rate {
            let tick = anim::cadence::movement_time(arena, layer, sample.time);
            reply["motion_frame"] = anim::frame_index(tick, rate).into();
        }
    } else {
        if args.get("frame").is_none() {
            return Err("Supply an explicit zero-based frame for a light edit.".into());
        }
        if let Some(reason) = issue(arena, picture, entity, sample) {
            return Err(reason.into());
        }
        let edit = edit(arena, entity, sample, action, args)?;
        cx.apply(ArenaEdit(edit)).map_err(err)?;
    }
    // Removal can expose an interpolated value. Read the actual result
    // from the same layer after the transaction, without moving the playhead.
    let arena = cx.arena();
    let entity = arena.get_by_id(layer).map_err(err)?;
    if let (Json::Object(output), Json::Object(properties)) =
        (&mut reply, describe(arena, picture, entity, sample))
    {
        output.extend(properties);
    }
    Ok(reply)
}
