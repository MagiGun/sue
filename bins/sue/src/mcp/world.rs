//! Direct World Space edits on the active picture. A tool call builds one
//! native arena transaction, including any new timeline row or cel.

use serde_json::{Value, json};
use std::collections::BTreeSet;
use sue_core::{Arena, Entity, EntityId, Time, txn::Rename};
use sue_model::picture;
use sue_paint::anim::{
    self,
    cels::drawing::{self, Role},
    motion, setup,
};
use sue_paint::doc::{self, Edit};
use sue_paint::figure;
use sue_paint::three::{self, Placement, View3D, world};
use sue_wm::{AppletContext, ArenaEdit};

mod lighting;

pub(super) fn read_only(action: &Value) -> bool {
    matches!(
        action.as_str(),
        Some("list" | "rig" | "light" | "preview_light")
    )
}

// Reject misplaced fields as well as unknown ones. In particular, a typo
// in a target or key must never silently modify another layer or frame.
const ACTIONS: &[(&str, &str)] = &[
    ("list", "camera frame"),
    ("light", "camera frame offset member"),
    ("set_shadows", "camera member casts receives"),
    ("preview_light", "camera frame lighting points side"),
    ("set_light", "camera lighting"),
    ("key_light", "camera frame lighting ease replace"),
    ("reset_light", "camera frame ease replace"),
    ("ease_light", "camera frame ease replace"),
    ("remove_light_key", "camera frame"),
    ("new_camera", "name"),
    ("save_shot", "camera name frame"),
    ("replace_shot", "camera shot frame"),
    ("rename_shot", "camera shot name"),
    ("delete_shot", "camera shot"),
    ("use_shot", "camera shot frame ease"),
    ("cut_shot", "camera shot frame"),
    ("new_plane", "camera frame name"),
    ("add_model", "camera frame model name"),
    ("attach", "camera member"),
    ("detach", "camera member"),
    ("rig", "camera member frame joint"),
    (
        "pose",
        "camera member preset left_hand right_hand joint bend twist swing frame ease",
    ),
    (
        "key_figure",
        "camera member frame preset left_hand right_hand joint bend twist swing ease",
    ),
    ("ease_figure", "camera member frame ease"),
    ("remove_figure_key", "camera member frame"),
    ("bind", "camera member parent joint snap frame"),
    ("release", "camera member frame"),
    ("animate_plane", "camera member"),
    ("new_cel", "camera member frame"),
    ("duplicate_cel", "camera member frame"),
    ("mark_cel", "camera member frame role"),
    ("facing", "camera member frame facing"),
    ("place", "camera member frame x y z yaw pitch roll scale"),
    (
        "key_placement",
        "camera member frame x y z yaw pitch roll scale ease",
    ),
    (
        "key_camera",
        "camera frame yaw pitch pan_x pan_y distance fov travel manga ease",
    ),
];

const NUMBERS: &[(&str, f64, f64)] = &[
    ("x", -500., 500.),
    ("y", -500., 500.),
    ("z", -500., 500.),
    ("yaw", -3600., 3600.),
    ("pitch", -3600., 3600.),
    ("roll", -3600., 3600.),
    ("scale", 0.05, 20.),
    ("pan_x", -500., 500.),
    ("pan_y", -500., 500.),
    ("distance", 0.5, 500.),
    ("fov", 5., 150.),
    ("travel", -500., 500.),
    ("manga", 0., 1.),
    ("bend", -360., 360.),
    ("twist", -360., 360.),
    ("swing", -360., 360.),
];

fn models() -> impl Iterator<Item = String> {
    three::SHAPES
        .into_iter()
        .chain(["House", "Tower", "Figure"])
        .map(str::to_ascii_lowercase)
}

pub(super) fn schema() -> Value {
    let names: Vec<_> = ACTIONS.iter().map(|(name, _)| *name).collect();
    let mut properties = json!({
        "action": {"type":"string", "enum":names,
            "description":ACTIONS.iter().map(|(action,fields)| format!("{action} accepts {fields}")).collect::<Vec<_>>().join(". ")},
        "shot":{"type":"integer","minimum":0,"maximum":world::shots::MAX_SHOTS-1,"description":"Zero-based index in this camera's shots from list. Refresh after deleting shots."},
        "camera": {"type":"string", "format":"uuid", "description":"World camera ID. Defaults to the topmost camera."},
        "member": {"type":"string", "format":"uuid", "description":sue_lang::tr!("paint","world-track-mcp-attach")},
        "frame": {"type":"integer", "minimum":0, "maximum":99999, "description":"Zero-based. Required for keys, animated poses, new_cel, duplicate_cel and mark_cel. Sampling defaults to frame 0."},
        "parent": {"type":"string","format":"uuid","description":"A different member in this camera."},
        "joint":{"type":"integer","minimum":0,"description":"Zero-based index from rig. On rig, include it for the joint socket in world coordinates. On pose or key_figure, specify at least one angle with it."},
        "preset":{"type":"string","description":"A pose name from rig."},
        "left_hand":{"type":"string","description":"Anatomical left hand preset from rig.hand_presets, on a body figure."},
        "right_hand":{"type":"string","description":"Anatomical right hand preset from rig.hand_presets, on a body figure."},
        "snap":{"type":"boolean","description":"Move to parent or joint when binding. Defaults to false, preserving world placement."},
        "role": {"type":"string","enum":Role::ALL.into_iter().map(Role::name).chain(["clear"]).collect::<Vec<_>>()},
        "name": {"type":"string", "minLength":1, "maxLength":128, "description":"Layer name, or a unique shot name of up to 80 characters for save_shot and rename_shot."},
        "model": {"type":"string", "enum":models().collect::<Vec<_>>()},
        "facing": {"type":"string", "enum":["camera","fixed","inherit","align"],
            "description":"Follow camera, use stored angles, inherit world default, or turn toward this shot once and stay fixed."},
        "ease": {"type":"string", "enum":["linear","smooth","hold"], "description":"Interpolation for new keys. Defaults to smooth."}
    });
    lighting::extend_schema(&mut properties);
    for &(name, min, max) in NUMBERS {
        properties[name] = json!({"type":"number","minimum":min,"maximum":max});
    }
    json!({
        "name":"sue_world",
        "description": concat!(
            "Inspect or edit the active picture's World Space. list returns cameras, evaluated member placements and held_cel IDs. ",
            "Use new_camera, then new_plane, add_model (model required), or attach. ",
            "list shows casts and receives per member. set_shadows changes one or both switches on the direct member for all frames. ",
            "light inspects shared camera lighting. preview_light samples an isolated shot at points or as a PNG with side. ",
            "Use set_light for static controls or just enabled, key_light to capture all ten numeric channels, reset_light to key defaults and ease_light or remove_light_key to change an existing frame. The enabled switch applies across the whole shot. ",
            "list reports source_kind and live_source. A live plane keeps its original native layers. detach returns the source to flat compositing and keeps its placement. ",
            "save_shot remembers the playhead lens under a name. list returns shots and camera_keys. use_shot keys a move, cut_shot changes instantly and holds. Both need frame on a timeline. ",
            "rig samples joints, limits, presets and intrinsic model_placement at frame. figure_keys lists pose frames only. figure_keyed indicates active animation. ",
            "pose and key_figure apply a preset, then left_hand and right_hand, then joint angles (bend, twist, swing) in degrees. Omit frame and ease for a static figure. Animated figures require frame. Disabled or incomplete figure keys must be restored before posing. ",
            "key_figure requires member and frame on a timeline. New keys default to smooth. Editing a key preserves its interpolation. ",
            "rig returns figure_ease (null between keys, mixed for different curves). ease_figure requires frame and ease. remove_figure_key deletes only the pose at frame, keeping the camera and placement. ",
            "bind follows a parent or joint. release unlinks at the displayed position. Specify frame for the desired pose. Placement offsets are local. world_placement and parent_socket are evaluated. ",
            "animate_plane converts a raster plane to a cel folder, preserving its drawing, and starts a 24-frame timeline if absent. ",
            "Use the returned member for new_cel or duplicate_cel. Occupied assignments advance to the next free frame. ",
            "mark_cel sets a role on the exposed drawing across holds and repeats. list returns its drawing_role. ",
            "facing sets the member's facing mode. place edits x/y/z in world units, yaw/pitch/roll in degrees and scale. ",
            "On animated layers specify frame to place a key. key_placement and key_camera require a timeline. ",
            "Camera fields are yaw, pitch (-89 to 89), pan_x, pan_y, distance, fov, travel and manga. ",
            "Omitted fields keep their sampled values. Each edit is one undo step."
        ),
        "inputSchema":{"type":"object","properties":properties,"required":["action"],"additionalProperties":false}
    })
}

fn validate(args: &Value) -> Result<&str, String> {
    let action = args
        .get("action")
        .and_then(Value::as_str)
        .ok_or("Expected action")?;
    let (_, allowed) = ACTIONS
        .iter()
        .find(|(name, _)| *name == action)
        .ok_or("Unknown World Space action")?;
    for (key, value) in args.as_object().ok_or("Expected an object")? {
        if key == "action" {
            continue;
        }
        if !allowed
            .split_whitespace()
            .any(|field| field == key.as_str())
        {
            return Err(format!("Unexpected field {key} for {action}"));
        }
        if let Some(&(_, low, high)) = NUMBERS.iter().find(|(name, _, _)| *name == key.as_str())
            && !value
                .as_f64()
                .is_some_and(|v| v.is_finite() && (low..=high).contains(&v))
        {
            return Err(format!("{key} must be a number from {low} to {high}"));
        }
    }
    if let Some(name) = args.get("name")
        && !name.as_str().is_some_and(|s| {
            !s.trim().is_empty() && s.chars().count() <= 128 && !s.contains(char::is_control)
        })
    {
        return Err("Expected a layer name of 1 to 128 characters".into());
    }
    if args.get("snap").is_some_and(|s| !s.is_boolean()) {
        return Err("Expected snap to be true or false".into());
    }
    if action == "place" && !NUMBERS.iter().any(|(name, _, _)| args.get(*name).is_some()) {
        return Err("Expected at least one placement value".into());
    }
    Ok(action)
}

fn id(args: &Value, field: &str) -> Result<EntityId, String> {
    args[field]
        .as_str()
        .and_then(|s| {
            if s.len() != 36 {
                return None;
            }
            let id = s.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(s)).then_some(id)
        })
        .ok_or_else(|| format!("Expected a {field} UUID"))
}

fn editable(arena: &Arena, pic: EntityId, id: EntityId) -> bool {
    let timeline = anim::timeline(arena, pic);
    std::iter::once(id)
        .chain(doc::folders_around(arena, id))
        .all(|layer| {
            arena.get_by_id(layer).is_ok_and(|entity| {
                let style = picture::LayerStyle::of(entity);
                !picture::is_locked(entity) && style.visible && style.opacity > 0.
            }) && timeline.is_none_or(|sequence| {
                sequence.tracks.iter().all(|row| {
                    !row.locked
                        || (setup::track_layer(row) != Some(layer)
                            && anim::track_folder(row) != Some(layer))
                })
            })
        })
}

fn pose(arena: &Arena, layer: &Entity, time: Option<Time>) -> Placement {
    time.and_then(|t| motion::placement_at(arena, layer.id(), t))
        .unwrap_or_else(|| Placement::of(layer))
}

fn coordinates(at: Placement) -> Value {
    let [x, y, z] = at.position;
    let [yaw, pitch, roll] = at.turn;
    json!({"x":x,"y":y,"z":z,"yaw":yaw,"pitch":pitch,"roll":roll,"scale":at.scale})
}

fn lens(view: &View3D) -> Value {
    json!({"yaw":view.yaw, "pitch":view.pitch, "pan_x":view.pan[0], "pan_y":view.pan[1],
        "distance":view.distance, "fov":view.fov, "travel":view.travel, "manga":view.manga})
}

fn inspect(
    arena: &Arena,
    pic: EntityId,
    camera: EntityId,
    frame: u32,
    time: Option<Time>,
    writable: bool,
) -> Vec<Value> {
    let sampled = setup::frame_view(arena, pic, frame, None, None);
    let camera_path = writable && super::light::path(arena, pic, camera);
    world::members(arena, pic, camera)
        .into_iter()
        .filter_map(|member| {
            let layer = arena.get_by_id(member).ok()?;
            let animated = anim::is_animation_folder(arena, member);
            let kind = if animated {
                "animated_plane"
            } else if three::is_3d(arena, member) {
                "model"
            } else {
                "plane"
            };
            let source_kind = match layer.class() {
                sue_paint::vector::CLASS => "vector",
                doc::TEXT => "text",
                _ if animated => "animation",
                _ if kind == "model" => "model",
                _ if doc::is_folder(arena, member) => "folder",
                _ => "raster",
            };
            let held = world::cels::held(arena, pic, member, frame);
            let facing = match world::plane_facing(arena, member) {
                None if kind == "model" => "fixed",
                None => "inherit",
                Some(true) => "camera",
                Some(false) => "fixed",
            };
            let parent=world::parent(arena,member);
            let position=pose(arena,layer,time);
            let basis = parent.and_then(|_| world::placement_frame(arena, camera, member, sampled.as_ref()));
            let displayed = basis.map_or(position, |basis| basis.displayed);
            let socket = parent.filter(|_| basis.is_some())
                .and_then(|p| world::socket(arena, camera, p, sampled.as_ref()));
            Some(json!({
                "id":member.to_string(),"name":layer.name(),"kind":kind,
                "source_kind":source_kind,"live_source":world::is_live_plane(arena, member),
                "editable":writable && editable(arena, pic, member),
                "casts":world::lighting::casts(arena,member),
                "receives":world::lighting::receives(arena,member),
                "shadows_editable":camera_path && lighting::shadow_editable(arena,pic,member),
                "placement":coordinates(position),"world_placement":coordinates(displayed),
                "figure":figure::of_layer(arena,member).is_some(),
                "figure_keyed":sampled.as_ref().is_some_and(|view| view.figure(member).is_some()),
                "parent":parent.map(|p|p.member.to_string()),"joint":parent.and_then(|p|p.joint),
                "parent_socket":socket.map(coordinates),
                "broken_parent":world::has_parent(arena,member)&&basis.is_none(),
                "keyed":motion::placement_keyed(arena, member),
                "facing":facing, "faces_camera":world::faces_camera(arena, camera, member),
                "held_cel":held.map(|cel| cel.to_string()),
                "drawing_role":held.and_then(|id|arena.get_by_id(id).ok()).and_then(Role::of).map(Role::name)
            }))
        })
        .collect()
}

fn joint(args: &Value) -> Result<Option<usize>, String> {
    args.get("joint")
        .map(|n| {
            n.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| "Expected a joint index from rig".to_owned())
        })
        .transpose()
}

fn rig(
    arena: &Arena,
    member: EntityId,
    time: Option<Time>,
) -> Result<(figure::Body, motion::figure::Sample), String> {
    let model = figure::of_layer(arena, member)
        .and_then(|id| arena.get_by_id(id).ok())
        .ok_or("Choose a drawing figure")?;
    let mut body = figure::Body::of(model);
    let sample = motion::figure::current(arena, member, time.unwrap_or(Time::ZERO))
        .ok_or("The figure's skeleton or pose is unavailable")?;
    body.place = sample.place;
    Ok((body, sample))
}

// A member can also carry camera, opacity and World placement curves.
// Only this skeleton's pose keys count, even when playback is disabled.
fn figure_times(arena: &Arena, member: EntityId) -> BTreeSet<Time> {
    let Some(animation) = arena
        .get_by_id(member)
        .ok()
        .and_then(|entity| entity.ext::<sue_model::Animation>())
    else {
        return BTreeSet::new();
    };
    motion::figure::channels(arena, member)
        .into_iter()
        .filter_map(|name| animation.channel(&name))
        .flat_map(|curve| curve.keys().iter().map(|key| key.time))
        .collect()
}

fn figure_frames(arena: &Arena, pic: EntityId, member: EntityId) -> BTreeSet<u32> {
    let Some(sequence) = anim::timeline(arena, pic) else {
        return BTreeSet::new();
    };
    let rate = sequence.rate;
    let length = anim::length(arena, pic);
    figure_times(arena, member)
        .into_iter()
        .filter_map(|time| {
            // As for camera shots, a rounded frame boundary can lie just
            // below its nominal time at rates such as 23 fps.
            let frame = anim::frame_index(time, rate);
            u32::try_from(frame).ok().filter(|&n| n < length)
        })
        .collect()
}

fn pose_ease(timing: Option<motion::figure::Timing>, adding: Option<motion::Ease>) -> Value {
    if let Some(keys) = timing
        && let Some(current) = keys.here
    {
        if keys.mixed || (keys.partial && adding.is_some_and(|mode| mode != current)) {
            return json!("mixed");
        }
        return json!(current.name());
    }
    json!(adding.map(motion::Ease::name))
}

fn apply_hands(
    body: &figure::Body,
    pose: &mut figure::Pose,
    args: &Value,
    reply: &mut Value,
) -> Result<bool, String> {
    let mut changed = false;
    for (key, side) in [
        ("left_hand", figure::Side::Left),
        ("right_hand", figure::Side::Right),
    ] {
        let Some(requested) = args.get(key) else {
            continue;
        };
        if body.kind != figure::Kind::Body {
            return Err(format!(
                "{key} needs a body figure. Use rig for available presets"
            ));
        }
        let index = figure::HAND_PRESETS
            .iter()
            .position(|name| {
                requested
                    .as_str()
                    .is_some_and(|s| name.eq_ignore_ascii_case(s))
            })
            .ok_or_else(|| format!("Unknown {key} preset. Use rig to list hand_presets"))?;
        figure::hand_onto_body(body, pose, side, &figure::hand_pose(body, index));
        reply[key] = json!(figure::HAND_PRESETS[index]);
        changed = true;
    }
    Ok(changed)
}

fn apply_pose(
    arena: &Arena,
    member: EntityId,
    time: Option<Time>,
    ease: motion::Ease,
    args: &Value,
    reply: &mut Value,
) -> Result<Edit, String> {
    if figure::of_layer(arena, member)
        .and_then(|id| arena.get_by_id(id).ok())
        .is_some_and(picture::is_locked)
    {
        return Err("The figure model is locked".into());
    }
    let (body, mut sample) = rig(arena, member, time)?;
    let explicit = args["action"] == "key_figure";
    let active = motion::figure::keyed(arena, member);
    if !active && !figure_times(arena, member).is_empty() {
        return Err(
            "Figure keys are disabled or incomplete. Enable or repair them before posing.".into(),
        );
    }
    let key_time = if explicit || active {
        if args.get("frame").is_none() {
            return Err("Specify frame to pose an animated figure".into());
        }
        Some(time.ok_or("Create a timeline before adding a figure key")?)
    } else {
        if args.get("frame").is_some() || args.get("ease").is_some() {
            return Err(
                "Use key_figure to start animation, or omit frame and ease for a static pose"
                    .into(),
            );
        }
        None
    };
    let pose = &mut sample.pose;
    let index = joint(args)?;
    let channels = ["bend", "twist", "swing"];
    let adjust = channels.iter().any(|&key| args.get(key).is_some());
    if index.is_some() != adjust {
        return Err("Specify a joint and at least one angle together".into());
    }
    if let Some(preset) = args.get("preset") {
        let i = body
            .presets()
            .iter()
            .position(|name| {
                preset
                    .as_str()
                    .is_some_and(|s| name.eq_ignore_ascii_case(s))
            })
            .ok_or("Unknown preset. Use rig to list available names")?;
        *pose = body.preset(i);
        reply["preset"] = json!(body.presets()[i]);
    }
    if !apply_hands(&body, pose, args, reply)?
        && args.get("preset").is_none()
        && !adjust
        && !explicit
    {
        return Err("Expected a pose, a hand preset or a joint adjustment".into());
    }
    if let Some(index) = index {
        let mut angles = *pose.0.get(index).ok_or("Invalid joint index")?;
        for (angle, key) in angles.iter_mut().zip(channels) {
            if let Some(value) = args[key].as_f64() {
                *angle = value as f32;
            }
        }
        // Use the inspector's own wrap, nearest stop and hand limits.
        pose.set_turn(&body, index, angles, true);
        reply["joint"] = json!(index);
        reply["angles"] = json!(pose.0[index]);
    }
    reply["figure_keyed"] = json!(key_time.is_some());
    if let Some(t) = key_time {
        reply["ease"] = pose_ease(motion::figure::timing(arena, member, t), Some(ease));
        return motion::figure::key(arena, member, t, &sample, ease)
            .ok_or_else(|| "Cannot key a locked or invalid figure".into());
    }
    figure::set_pose(arena, member, &sample.pose, &sue_lang::tr!("paint", "pose"))
        .ok_or_else(|| "Could not draw the posed model".into())
}

fn edit_shot(
    arena: &Arena,
    camera: EntityId,
    args: &Value,
    reply: &mut Value,
    view: View3D,
    time: Option<Time>,
    ease: motion::Ease,
) -> Result<Edit, String> {
    use world::shots;
    let action = args["action"].as_str().ok_or("Missing action")?;
    let list = shots::list(arena, camera)?;
    let name = || args["name"].as_str().ok_or("Expected a unique shot name");
    if action == "save_shot" {
        reply["shot"] = json!(list.len());
        return shots::remember(arena, camera, name()?, &view);
    }
    let index = args["shot"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&i| i < list.len())
        .ok_or("Expected an existing shot index from list")?;
    reply["shot"] = json!(index);
    match action {
        "delete_shot" => shots::delete(arena, camera, index),
        "rename_shot" => shots::rename(arena, camera, index, name()?),
        "replace_shot" => shots::replace(arena, camera, index, &view),
        "use_shot" | "cut_shot" => {
            if time.is_some() && args.get("frame").is_none() {
                return Err("Specify frame for this shot".into());
            }
            let lens_view = list[index].view(view);
            reply["view"] = lens(&lens_view);
            if action == "cut_shot" {
                shots::cut(
                    arena,
                    camera,
                    time.ok_or("Create a timeline before cutting")?,
                    &lens_view,
                )
            } else {
                shots::recall(arena, camera, index, time, ease)
            }
        }
        _ => Err("Unknown shot action".into()),
    }
}

fn named(args: &Value, id: EntityId, edit: Edit) -> Edit {
    match args["name"].as_str() {
        Some(name) => edit.then(Rename::new(id, name.trim())),
        None => edit,
    }
}

fn plan(arena: &Arena, pic: EntityId, args: &Value) -> Result<(Option<Edit>, Value), String> {
    let action = validate(args)?;
    let picture = arena.get_by_id(pic).map_err(|_| "No active picture")?;
    let size = picture::size(picture)
        .filter(|size| {
            picture::is_picture(picture)
                && size.iter().all(|side| (1..=doc::MAX_SIDE).contains(side))
        })
        .ok_or("Invalid picture dimensions")?;
    let timeline = anim::timeline(arena, pic);
    let length = timeline.map_or(1, |_| anim::length(arena, pic));
    if action == "key_figure" && timeline.is_none() {
        return Err("Create a timeline before adding a figure key".into());
    }
    let frame = match args.get("frame") {
        Some(value) => value
            .as_u64()
            .filter(|n| *n < u64::from(length))
            .ok_or_else(|| format!("Expected frame from 0 to {}", length - 1))?
            as u32,
        None if matches!(
            action,
            "key_camera"
                | "key_placement"
                | "key_figure"
                | "ease_figure"
                | "remove_figure_key"
                | "new_cel"
                | "duplicate_cel"
                | "mark_cel"
        ) =>
        {
            return Err("Expected frame".into());
        }
        None => 0,
    };
    let time = timeline.map(|s| Time::from_frames(i64::from(frame), s.rate));
    let ease = match args.get("ease") {
        None if action == "ease_figure" => return Err("Expected ease".into()),
        None => motion::Ease::Smooth,
        Some(value) => match value.as_str() {
            Some("smooth") => motion::Ease::Smooth,
            Some("linear") => motion::Ease::Linear,
            Some("hold") => motion::Ease::Hold,
            _ => return Err("Expected smooth, linear or hold".into()),
        },
    };
    let cameras: Vec<_> = picture::layers(arena, pic)
        .into_iter()
        .rev()
        .filter(|&layer| world::is_world(arena, layer))
        .collect();
    let camera = if args.get("camera").is_some() {
        let selected = id(args, "camera")?;
        if !cameras.contains(&selected) {
            return Err("Camera does not belong to the active picture".into());
        }
        Some(selected)
    } else {
        cameras.first().copied()
    };
    if !read_only(&args["action"]) && picture::is_locked(picture) {
        return Err("The picture is locked".into());
    }
    let tracked = |id, edit| setup::with_layer_track(arena, pic, id, edit);
    if action == "new_camera" {
        let (edit, created) = world::create(arena, pic, None)?;
        return Ok((
            Some(tracked(created, named(args, created, edit))),
            json!({"camera":created.to_string()}),
        ));
    }
    let mut reply = json!({"camera":camera.map(|id| id.to_string()),"frame":frame});
    if action == "list" {
        reply["picture"] = json!(pic.to_string());
        reply["size"] = json!(size);
        reply["cameras"] = json!(cameras.iter().map(ToString::to_string).collect::<Vec<_>>());
        reply["members"] = json!([]);
        reply["frames"] = json!(length);
        reply["fps"] = json!(timeline.map(anim::fps));
        if camera.is_none() {
            return Ok((None, reply));
        }
    }
    let camera = camera.ok_or("Create a World Space camera first with new_camera")?;
    let camera_layer = arena.get_by_id(camera).map_err(|_| "Camera missing")?;
    let mut view = time
        .and_then(|t| motion::camera_at(arena, camera, t))
        .unwrap_or_else(|| View3D::of(camera_layer));
    let writable = !picture::is_locked(picture) && editable(arena, pic, camera);
    if action == "list" {
        match world::shots::list(arena, camera) {
            Ok(saved) => {
                reply["shots"] = Value::Array(
                    saved
                        .iter()
                        .enumerate()
                        .map(|(index, shot)| {
                            json!({
                                "index":index,"name":shot.name,"view":lens(&shot.view(view))
                            })
                        })
                        .collect(),
                )
            }
            Err(message) => reply["shots_error"] = json!(message),
        }
        reply["camera_keys"] = json!(world::shots::key_frames(arena, camera));
        lighting::summary(arena, camera_layer, time, &mut reply);
        reply["view"] = lens(&view);
        reply["name"] = json!(camera_layer.name());
        reply["editable"] = json!(writable);
        reply["members"] = Value::Array(inspect(arena, pic, camera, frame, time, writable));
        return Ok((None, reply));
    }
    if lighting::handles(action) {
        return lighting::plan(arena, pic, camera_layer, args, reply);
    }
    if action == "rig" {
        let member = id(args, "member")?;
        if picture::picture_of(arena, member) != Some(pic)
            || world::owner(arena, member) != Some(camera)
            || world::member(arena, member) != member
        {
            return Err("Choose a figure in this World Space".into());
        }
        let (body, current) = rig(arena, member, time)?;
        reply["figure_keys"] = json!(figure_frames(arena, pic, member));
        reply["figure_keyed"] = json!(motion::figure::keyed(arena, member));
        reply["model_placement"] = coordinates(current.place);
        let keys = time.and_then(|t| motion::figure::timing(arena, member, t));
        reply["figure_ease"] = pose_ease(keys, None);
        reply["partial_pose"] = json!(keys.is_some_and(|t| t.partial));
        let hands: &[&str] = if body.kind == figure::Kind::Body {
            &figure::HAND_PRESETS
        } else {
            &[]
        };
        reply["hand_presets"] = json!(hands);
        if let Some(index) = joint(args)? {
            if index >= current.pose.0.len() {
                return Err("Invalid joint index".into());
            }
            let sampled = setup::frame_view(arena, pic, frame, None, None);
            let parent = world::Parent {
                member,
                joint: Some(index),
            };
            let socket = world::socket(arena, camera, parent, sampled.as_ref())
                .ok_or("The joint or parent link cannot be resolved")?;
            reply["joint"] = json!(index);
            reply["socket"] = coordinates(socket);
        }
        reply["presets"] = json!(body.presets());
        reply["member"] = json!(member.to_string());
        reply["joints"]=Value::Array(body.joints().iter().enumerate().map(|(i,j)|json!({
           "id":i,"name":j.name,"parent":j.parent,"angles":current.pose.0.get(i),"limits":figure::limits(&body,i)
        })).collect());
        return Ok((None, reply));
    }
    if !writable {
        return Err("Camera, parent folder or timeline row is protected".into());
    }
    if ![
        view.yaw,
        view.pitch,
        view.distance,
        view.fov,
        view.pan[0],
        view.pan[1],
        view.travel,
        view.manga,
    ]
    .into_iter()
    .all(f32::is_finite)
    {
        return Err("Camera view contains a non-finite value".into());
    }
    let num = |key: &str, value: f32| args[key].as_f64().map_or(value, |n| n as f32);
    if action.ends_with("_shot") {
        let edit = edit_shot(arena, camera, args, &mut reply, view, time, ease)?;
        return Ok((Some(edit), reply));
    }
    if action == "key_camera" {
        let t = time.ok_or("Create a timeline before adding a camera key")?;
        view.yaw = num("yaw", view.yaw);
        view.pitch = num("pitch", view.pitch);
        if !(-89.0..=89.0).contains(&view.pitch) {
            return Err("Camera pitch must be from -89 to 89".into());
        }
        view.distance = num("distance", view.distance);
        view.fov = num("fov", view.fov);
        view.pan = [num("pan_x", view.pan[0]), num("pan_y", view.pan[1])];
        view.travel = num("travel", view.travel);
        view.manga = num("manga", view.manga);
        reply["view"] = lens(&view);
        let edit = motion::key_camera(arena, camera, t, &view, ease);
        return Ok((Some(tracked(camera, edit)), reply));
    }
    if matches!(action, "new_plane" | "add_model") {
        let (edit, member) = if action == "new_plane" {
            world::add_plane_in_view(arena, pic, camera, &view)?
        } else {
            let model = args["model"].as_str().ok_or("Expected model")?;
            let kind = models()
                .position(|name| name == model)
                .ok_or("Unknown native model")?;
            world::add_object_in_view(arena, pic, camera, kind, &view)?
        };
        reply["member"] = json!(member.to_string());
        return Ok((Some(tracked(member, named(args, member, edit))), reply));
    }

    // Shadow switches belong to the whole member, including every
    // exposure in a cel track. Check the original source and the root.
    if action == "set_shadows" {
        return lighting::set_shadows(arena, pic, camera, args, reply);
    }
    let member = id(args, "member")?;
    if picture::picture_of(arena, member) != Some(pic) || !editable(arena, pic, member) {
        return Err("Member is missing, hidden, locked or outside the active picture".into());
    }
    reply["member"] = json!(member.to_string());
    if action == "attach" {
        let edit = world::attach(arena, pic, camera, member)?;
        // Existing exposure folders already own their timeline rows.
        let edit = if anim::is_animation_folder(arena, member) {
            edit
        } else {
            tracked(member, edit)
        };
        return Ok((Some(edit), reply));
    }
    if world::owner(arena, member) != Some(camera) {
        return Err("Choose a member of this camera from list".into());
    }
    // Other actions never redirect a cel or an unrelated child.
    // Retain the checks on the requested layer as well as the root.
    let root = world::member(arena, member);
    let live = world::is_live_plane(arena, root);
    if root != member {
        if !live
            || !matches!(action, "place" | "key_placement" | "facing" | "detach")
            || world::owner(arena, root) != Some(camera)
            || !editable(arena, pic, root)
        {
            return Err("Choose a direct member of this camera from list".into());
        }
        reply["requested_layer"] = json!(member.to_string());
        reply["member"] = json!(root.to_string());
    }
    let member = root;
    if live
        && matches!(
            action,
            "animate_plane" | "new_cel" | "duplicate_cel" | "mark_cel"
        )
    {
        return Err("Keep this source editable. Use key_placement to animate it or choose a raster plane for cels.".into());
    }
    let edit = match action {
        "detach" => world::detach(arena, camera, member)?,
        "bind" | "release" => {
            let sampled = setup::frame_view(arena, pic, frame, None, None);
            if action == "release" {
                world::release(arena, camera, member, sampled.as_ref())?
            } else {
                let parent = world::Parent {
                    member: id(args, "parent")?,
                    joint: joint(args)?,
                };
                let snap = args["snap"].as_bool().unwrap_or(false);
                let attach = if snap { world::snap } else { world::bind };
                reply["parent"] = json!(parent.member.to_string());
                reply["joint"] = json!(parent.joint);
                attach(arena, camera, member, parent, sampled.as_ref())?
            }
        }
        "ease_figure" | "remove_figure_key" => {
            let t = time.ok_or("This picture has no timeline")?;
            if action == "ease_figure" {
                reply["ease"] = json!(ease.name());
                motion::figure::set_ease(arena, member, t, ease)
            } else {
                reply["removed"] = json!(true);
                motion::figure::remove(arena, member, t)
            }
            .ok_or("Choose an editable figure with a pose key at this frame")?
        }
        "pose" | "key_figure" => {
            let edit = apply_pose(arena, member, time, ease, args, &mut reply)?;
            if args.get("frame").is_some() {
                tracked(member, edit)
            } else {
                edit
            }
        }
        "animate_plane" => {
            let (edit, folder, _) = world::cels::convert(arena, pic, camera, member)?;
            reply["member"] = json!(folder.to_string());
            reply["cel"] = json!(member.to_string());
            edit
        }
        "mark_cel" => {
            let seq = timeline.ok_or("Create a timeline first")?;
            let track = anim::track_of(seq, member).ok_or("Choose an animated plane")?;
            let cel = drawing::target(arena, pic, track, frame)
                .ok_or("Choose an unlocked drawing at this frame")?;
            let role = match args["role"].as_str() {
                Some("clear") => None,
                Some(name) => Some(Role::parse(name).ok_or("Unknown drawing role")?),
                None => return Err("Expected drawing role".into()),
            };
            reply["cel"] = json!(cel.id().to_string());
            reply["drawing_role"] = json!(role.map(Role::name));
            return Ok((drawing::mark(arena, pic, track, frame, role), reply));
        }
        "new_cel" | "duplicate_cel" => {
            let (edit, cel, at) = if action == "duplicate_cel" {
                anim::cels::duplicate_cel(arena, pic, member, frame)?
            } else {
                world::cels::new_cel(arena, pic, camera, member, frame)?
            };
            reply["cel"] = json!(cel.to_string());
            reply["frame"] = json!(at);
            edit
        }
        "facing" if args["facing"] != "align" => {
            let mode = match args["facing"].as_str() {
                Some("camera") => Some(true),
                Some("fixed") => Some(false),
                Some("inherit") => None,
                _ => return Err("Expected facing camera, fixed, inherit or align".into()),
            };
            world::set_plane_facing(arena, camera, member, mode)?
        }
        "facing" | "place" | "key_placement" => {
            let layer = arena.get_by_id(member).map_err(|_| "Member missing")?;
            let mut at = pose(arena, layer, time);
            let align = action == "facing";
            if align {
                let sampled = setup::frame_view(arena, pic, frame, None, None);
                let basis = world::placement_frame(arena, camera, member, sampled.as_ref())
                    .ok_or("Check the parent link")?;
                at = basis
                    .to_local(world::face_viewer(&view, basis.displayed))
                    .ok_or("Cannot express this offset")?;
            } else {
                at.position = [
                    num("x", at.position[0]),
                    num("y", at.position[1]),
                    num("z", at.position[2]),
                ];
                at.turn = [
                    num("yaw", at.turn[0]),
                    num("pitch", at.turn[1]),
                    num("roll", at.turn[2]),
                ];
                at.scale = num("scale", at.scale);
            }
            if action == "place" && args.get("frame").is_some() && !motion::keyframes_on(layer) {
                return Err("Use key_placement to move this plane at one frame, or omit frame for a static placement.".into());
            }
            let mut edit = world::place(arena, camera, member, &at)?;
            if action == "key_placement" || (time.is_some() && motion::keyframes_on(layer)) {
                if args.get("frame").is_none() {
                    return Err("Specify frame for an animated member".into());
                }
                let t = time.ok_or("Create a timeline before adding a placement key")?;
                edit = motion::key_placement(arena, member, t, &at, ease);
            }
            if align && world::plane_facing(arena, member) != Some(false) {
                edit = edit.then(world::set_plane_facing(arena, camera, member, Some(false))?);
            }
            reply["placement"] = coordinates(at);
            tracked(member, edit)
        }
        _ => return Err("Unknown World Space action".into()),
    };
    Ok((Some(edit), reply))
}

pub(super) fn run(
    cx: &mut AppletContext<'_>,
    picture: EntityId,
    args: &Value,
) -> Result<Value, String> {
    let (edit, mut reply) = plan(cx.arena(), picture, args)?;
    if let Some(edit) = edit {
        let refresh = if lighting::handles(args["action"].as_str().unwrap_or_default()) {
            Some((
                id(&reply, "camera")?,
                super::light::Sample::read(cx.arena(), picture, args)?,
            ))
        } else {
            None
        };
        cx.apply(ArenaEdit(edit))
            .map_err(|error| error.to_string())?;
        // Removing a key can expose different interpolation. Describe the
        // committed light from the camera without moving the playhead.
        if let Some((camera, sample)) = refresh
            && let Ok(entity) = cx.arena().get_by_id(camera)
        {
            lighting::describe(cx.arena(), picture, entity, sample, 0, &mut reply);
        }
    }
    Ok(reply)
}

#[cfg(test)]
mod figure_tests;
#[cfg(test)]
mod live_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{ReversibleTransaction, txn::SetProperty};

    pub(super) fn scene(arena: &mut Arena) -> EntityId {
        let (mut create, pic) = doc::create(&doc::NewPicture {
            width: 64,
            height: 48,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        create.apply(arena).unwrap();
        call(arena, pic, json!({"action":"new_camera"}));
        pic
    }

    pub(super) fn call(arena: &mut Arena, pic: EntityId, args: Value) -> Value {
        let (edit, reply) = plan(arena, pic, &args).unwrap();
        if let Some(mut edit) = edit {
            edit.apply(arena).unwrap();
        }
        reply
    }

    #[test]
    fn world_tool_samples_live_placements_camera_and_cels() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        let mut ask = |args| call(&mut arena, pic, args);
        let plane = ask(json!({"action":"new_plane","name":"Light"}));
        let folder = ask(json!({"action":"animate_plane","member":plane["member"]}));
        assert_eq!(folder["cel"], plane["member"]);
        let member = &folder["member"];
        let next = ask(json!({"action":"new_cel","member":member,"frame":0}));
        assert_eq!(next["frame"], 1);
        assert_ne!(next["cel"], folder["cel"]);
        for (f, x, yaw) in [(0, 0, 0), (10, 2, 40)] {
            ask(json!({"action":"key_camera","frame":f,"yaw":yaw,"ease":"linear"}));
            ask(json!({"action":"key_placement","frame":f,"member":member,"x":x,"ease":"linear"}));
        }
        ask(json!({"action":"key_camera","frame":5,"pitch":15}));
        ask(json!({"action":"key_placement","frame":5,"member":member,"y":3}));
        ask(json!({"action":"facing","member":member,"facing":"camera"}));
        let state = ask(json!({"action":"list","frame":5}));
        assert_eq!(state["view"]["yaw"], 20.0);
        let card = &state["members"][0];
        assert_eq!(card["id"], *member);
        assert_eq!(card["held_cel"], next["cel"]);
        assert_eq!(card["placement"]["x"], 1.0);
        assert_eq!(card["placement"]["y"], 3.0);
        assert_eq!(card["faces_camera"], true);

        // A single undo must restore both the sampled key and the facing mode.
        let args = json!({"action":"facing","member":member,"facing":"align","frame":5});
        let (edit, aligned) = plan(&arena, pic, &args).unwrap();
        let mut edit = edit.unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(aligned["placement"]["yaw"], 20.0);
        assert_eq!(aligned["placement"]["pitch"], -15.0);
        let list = json!({"action":"list","frame":5});
        assert_eq!(
            call(&mut arena, pic, list.clone())["members"][0]["facing"],
            "fixed"
        );
        edit.revert(&mut arena).unwrap();
        assert_eq!(call(&mut arena, pic, list), state);
    }

    #[test]
    fn world_tool_shots_round_trip_cut_and_seek_without_layer_keys() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        let mut ask = |args| call(&mut arena, pic, args);
        let shot = ask(json!({"action":"save_shot","name":"Normal"}));
        assert_eq!(shot["shot"], 0);
        let p = ask(json!({"action":"new_plane"}));
        let folder = ask(json!({"action":"animate_plane","member":p["member"]}));
        ask(json!({"action":"key_placement","frame":2,"member":folder["member"],"x":0.5}));
        ask(json!({"action":"key_camera","frame":6,"travel":0.9,"yaw":60}));
        ask(json!({"action":"save_shot","name":"Close","frame":6}));
        ask(json!({"action":"rename_shot","shot":0,"name":"Wide"}));
        let listing = ask(json!({"action":"list"}));
        assert_eq!(listing["shots"][0]["name"], "Wide");
        assert_eq!(listing["camera_keys"], json!([0, 6]));
        let before = ask(json!({"action":"list","frame":5}))["view"].clone();
        ask(json!({"action":"cut_shot","frame":7,"shot":0}));
        assert_eq!(ask(json!({"action":"list","frame":7}))["view"]["yaw"], 0.);
        assert_eq!(ask(json!({"action":"list","frame":6}))["view"]["yaw"], 60.);
        let after = ask(json!({"action":"list","frame":5}))["view"].clone();
        assert!((before["yaw"].as_f64().unwrap() - after["yaw"].as_f64().unwrap()).abs() < 0.0001);
        ask(json!({"action":"use_shot","frame":13,"shot":1,"ease":"linear"}));
        assert_eq!(ask(json!({"action":"list","frame":13}))["view"]["yaw"], 60.);
        ask(json!({"action":"delete_shot","shot":0}));
        assert_eq!(ask(json!({"action":"list"}))["shots"][0]["name"], "Close");
        for invalid in [
            json!({"action":"cut_shot","shot":0}),
            json!({"action":"use_shot","shot":1,"frame":8}),
            json!({"action":"save_shot","name":"Close"}),
            json!({"action":"delete_shot","shot":-1}),
        ] {
            assert!(plan(&arena, pic, &invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn world_tool_marks_and_duplicates_only_the_exposed_drawing() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        let mut ask = |args| call(&mut arena, pic, args);
        let plane = ask(json!({"action":"new_plane"}));
        let folder = ask(json!({"action":"animate_plane","member":plane["member"]}));
        let id = &folder["member"];
        ask(json!({"action":"mark_cel","member":id,"frame":1,"role":"key"}));
        let copy = ask(json!({"action":"duplicate_cel","member":id,"frame":3}));
        assert_eq!(copy["frame"], 3);
        assert_ne!(copy["cel"], folder["cel"]);
        assert_eq!(
            ask(json!({"action":"list","frame":0}))["members"][0]["drawing_role"],
            "key"
        );
        assert!(ask(json!({"action":"list","frame":3}))["members"][0]["drawing_role"].is_null());
        ask(json!({"action":"mark_cel","member":id,"frame":4,"role":"breakdown"}));
        assert_eq!(
            ask(json!({"action":"list","frame":3}))["members"][0]["drawing_role"],
            "breakdown"
        );
        for args in [
            json!({"action":"mark_cel","member":id,"frame":0,"role":"oops"}),
            json!({"action":"duplicate_cel","member":id}),
        ] {
            assert!(plan(&arena, pic, &args).is_err());
        }
    }

    #[test]
    fn world_tool_model_and_timeline_row_undo_together() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        assert!(
            schema()["inputSchema"]["properties"]["model"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("house"))
        );
        let source = picture::layers(&arena, pic)
            .into_iter()
            .find(|&id| !world::is_world(&arena, id))
            .unwrap();
        call(
            &mut arena,
            pic,
            json!({"action":"attach","member":source.to_string()}),
        );
        call(
            &mut arena,
            pic,
            json!({"action":"animate_plane","member":source.to_string()}),
        );
        let count = arena.len();
        let args = json!({"action":"add_model","model":"house","name":"Hut"});
        let (edit, reply) = plan(&arena, pic, &args).unwrap();
        let model = id(&reply, "member").unwrap();
        let mut edit = edit.unwrap();
        edit.apply(&mut arena).unwrap();
        assert!(three::model_of(&arena, model).is_some());
        assert_eq!(arena.get_by_id(model).unwrap().name(), "Hut");
        assert!(setup::track_of_layer(anim::timeline(&arena, pic).unwrap(), model).is_some());
        edit.revert(&mut arena).unwrap();
        assert_eq!(arena.len(), count);
        assert!(setup::track_of_layer(anim::timeline(&arena, pic).unwrap(), model).is_none());
    }

    #[test]
    fn world_tool_attaches_to_a_posed_wrist_and_releases_in_place() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        let actor = call(
            &mut arena,
            pic,
            json!({"action":"add_model","model":"figure"}),
        );
        let actor = &actor["member"];
        let prop = call(
            &mut arena,
            pic,
            json!({"action":"add_model","model":"sphere"}),
        );
        let p = &prop["member"];
        let rig = call(&mut arena, pic, json!({"action":"rig","member":actor}));
        assert!(rig["presets"].as_array().unwrap().contains(&json!("Wave")));
        assert!(rig["joints"][7]["name"].is_string());
        let joint = json!({"action":"bind","member":p,"parent":actor,"joint":7,"snap":true});
        let list = |a: &mut Arena| {
            call(a, pic, json!({"action":"list"}))["members"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == *p)
                .unwrap()
                .clone()
        };
        for invalid in [
            json!({"action":"bind","member":p,"parent":actor,"joint":99999}),
            json!({"action":"bind","member":p,"parent":actor,"joint":0.5}),
            json!({"action":"bind","member":p,"parent":actor,"snap":"true"}),
            json!({"action":"bind","member":actor,"parent":p,"joint":7}),
            json!({"action":"pose","member":actor,"joint":9999,"twist":1}),
            json!({"action":"pose","member":actor,"bend":-20}),
            json!({"action":"pose","member":actor,"joint":5}),
            json!({"action":"pose","member":actor,"preset":"??"}),
        ] {
            assert!(plan(&arena, pic, &invalid).is_err(), "{invalid}");
        }
        let mut lock = SetProperty::new(id(&prop, "member").unwrap(), picture::LOCKED, true);
        lock.apply(&mut arena).unwrap();
        assert!(plan(&arena, pic, &joint).is_err());
        lock.revert(&mut arena).unwrap();
        call(&mut arena, pic, joint);
        let down = list(&mut arena);
        assert_eq!(down["parent"], *actor);
        assert_eq!(down["joint"], 7);
        assert_eq!(down["broken_parent"], false);
        call(
            &mut arena,
            pic,
            json!({"action":"pose","member":actor,"preset":"Arms up"}),
        );
        let up = list(&mut arena);
        assert_ne!(up["world_placement"]["y"], down["world_placement"]["y"]);
        assert_eq!(up["placement"], down["placement"]);
        // This shoulder goes beyond a half turn. At 150 degrees,
        // -185 is the nearer physical stop. A 300 degree turn wraps.
        for (bend, expected) in [(90, 70.), (150, -185.), (300, -60.)] {
            let turn = call(
                &mut arena,
                pic,
                json!({"action":"pose","member":actor,"joint":5,"bend":bend}),
            );
            assert_eq!(turn["angles"][0], expected);
        }
        let before = list(&mut arena);
        call(
            &mut arena,
            pic,
            json!({"action":"place","member":actor,"x":1.5}),
        );
        let after = list(&mut arena);
        assert_ne!(
            after["world_placement"]["x"],
            before["world_placement"]["x"]
        );
        call(&mut arena, pic, json!({"action":"release","member":p}));
        let free = list(&mut arena);
        assert!(free["parent"].is_null());
        for field in ["x", "y", "z", "scale"] {
            assert!(
                (after["world_placement"][field].as_f64().unwrap()
                    - free["placement"][field].as_f64().unwrap())
                .abs()
                    < 0.0001
            );
        }
    }

    #[test]
    fn world_tool_rejects_bad_inputs_foreign_targets_and_locks() {
        let mut arena = Arena::new();
        let pic = scene(&mut arena);
        let other = scene(&mut arena);
        let foreign = call(&mut arena, other, json!({"action":"list"}));
        let plane = call(&mut arena, pic, json!({"action":"new_plane"}));
        let folder = call(
            &mut arena,
            pic,
            json!({"action":"animate_plane","member":plane["member"]}),
        );
        let member = &folder["member"];
        for args in [
            json!({"action":"new_plane","camera":foreign["camera"]}),
            json!({"action":"place","member":plane["member"],"x":1}),
            json!({"action":"place","member":member,"xx":1}),
            json!({"action":"place","member":member,"scale":0}),
            json!({"action":"key_camera","frame":0,"yaw":1e99}),
            json!({"action":"key_camera","frame":0,"pitch":90}),
            json!({"action":"key_placement","member":member,"frame":24}),
            json!({"action":"new_cel","member":member}),
        ] {
            assert!(plan(&arena, pic, &args).is_err(), "{args}");
        }
        let target = id(&folder, "member").unwrap();
        let args = json!({"action":"key_placement","member":member,"frame":2,"x":1});
        assert!(plan(&arena, pic, &args).is_ok());
        for layer in [target, id(&plane, "camera").unwrap(), pic] {
            let mut lock = SetProperty::new(layer, picture::LOCKED, true);
            lock.apply(&mut arena).unwrap();
            assert!(plan(&arena, pic, &args).is_err());
            lock.revert(&mut arena).unwrap();
        }
        let mut sequence = anim::timeline(&arena, pic).unwrap().clone();
        let row = anim::track_of(&sequence, target).unwrap();
        sequence.tracks[row].locked = true;
        anim::set(pic, sequence, "Lock row")
            .apply(&mut arena)
            .unwrap();
        assert!(plan(&arena, pic, &args).is_err());
        assert_eq!(
            call(&mut arena, pic, json!({"action":"list"}))["members"][0]["editable"],
            false
        );
        SetProperty::new(pic, picture::WIDTH, 0_i64)
            .apply(&mut arena)
            .unwrap();
        assert!(plan(&arena, pic, &json!({"action":"new_camera"})).is_err());
    }
}
