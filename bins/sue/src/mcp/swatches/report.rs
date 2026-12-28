//! Bounded reports. A swatch may have links on other canvases and keys
//! off this picture's grid. Do not round a foreign key onto a local frame.
use super::*;
use anim::color_pins::Pins;
use std::collections::HashMap;

pub(super) fn offset(args: &Json, key: &str) -> Result<usize, String> {
    args.get(key).map_or(Ok(0), |v| {
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("Use a nonnegative {key}."))
    })
}

pub(super) fn next(start: usize, count: usize) -> Option<usize> {
    let end = start.saturating_add(PAGE);
    (end < count).then_some(end)
}

fn title(arena: &Arena, id: EntityId) -> String {
    arena
        .get_by_id(id)
        .map(|e| e.name().chars().take(128).collect())
        .unwrap_or_default()
}

pub(super) fn transition(value: Transition) -> &'static str {
    match value {
        Transition::Hold => "hold",
        Transition::Linear => "linear",
    }
}

pub(super) fn color_value(value: Color) -> Json {
    let value = value.to_space(ColorSpace::Srgb);
    let [r, g, b] = color::bytes(value.rgb);
    let a = (value.alpha.clamp(0., 1.) * 255.).round() as u8;
    json!({"color":format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),"rgba":[r,g,b,a]})
}

fn sample(arena: &Arena, id: EntityId, clock: Clock, base: Color) -> Json {
    let time = clock.time();
    let key = time.and_then(|time| animation::exact(arena, id, time));
    let value = time
        .and_then(|time| animation::sample(arena, id, time))
        .unwrap_or(base);
    let mut result = color_value(value);
    result["frame"] = clock.frame.into();
    result["flicks"] = json!(time.map(Time::flicks));
    result["key"] = key.is_some().into();
    result["unsupported_key"] =
        (key.is_none() && time.is_some_and(|time| animation::occupied(arena, id, time))).into();
    result["transition"] = json!(key.map(|key| transition(key.transition)));
    result
}

pub(super) fn context(result: &mut Json, clock: Clock, action: &str) {
    result["action"] = action.into();
    result["history"] = "color.project".into();
    result["picture"] = clock.picture.to_string().into();
    result["frames"] = clock.frames.into();
    result["frame"] = clock.frame.into();
    result["rate"] = json!(clock.rate.map(|r| [r.numerator(), r.denominator()]));
}

pub(super) fn summary(arena: &Arena, clock: Clock, id: EntityId, uses: usize) -> Answer {
    let base = palette::color(arena, id).ok_or("Missing project swatch.")?;
    let mut result = sample(arena, id, clock, base);
    let base = color_value(base);
    result["base_color"] = base["color"].clone();
    result["base_rgba"] = base["rgba"].clone();
    result["swatch"] = id.to_string().into();
    result["name"] = title(arena, id).into();
    result["uses"] = uses.into();
    result["key_count"] = animation::times(arena, id).len().into();
    result["palette_locked"] = palette::writable(arena, id).is_err().into();
    Ok(result)
}

pub(super) fn list(
    arena: &Arena,
    clock: Clock,
    action: &str,
    ids: &[EntityId],
    start: usize,
) -> Answer {
    let page = ids.iter().copied().skip(start).take(PAGE);
    // Count only this page's fills in one pass, including closed pictures.
    let mut counts: HashMap<_, usize> = page.clone().map(|id| (id, 0)).collect();
    for (_, entity) in arena.iter() {
        if let Some(n) = palette::link(entity).and_then(|id| counts.get_mut(&id)) {
            *n += 1;
        }
    }
    let colors = page
        .map(|id| summary(arena, clock, id, counts[&id]))
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = json!({"count":ids.len(),"swatches":colors,"offset":start,"next_offset":next(start,ids.len())});
    if action == "add" {
        result["added"] = ids.len().into();
    }
    context(&mut result, clock, action);
    Ok(result)
}

fn key_time(clock: Clock, time: Time) -> Json {
    let mut exact = None;
    let mut visible = None;
    if let Some(rate) = clock.rate {
        let frame = anim::frame_index(time, rate);
        let grid = Time::from_frames(frame, rate);
        let inside = |n| u32::try_from(n).ok().filter(|&n| n < clock.frames);
        if grid == time {
            exact = inside(frame);
        }
        visible = inside(frame.saturating_add(i64::from(grid < time)));
    }
    json!({"frame":exact,"first_visible_frame":visible,"flicks":time.flicks()})
}

pub(super) fn key_value(clock: Clock, time: Time, key: ColorKey) -> Json {
    let mut result = key_time(clock, time);
    let value = color_value(key.color);
    result["color"] = value["color"].clone();
    result["rgba"] = value["rgba"].clone();
    result["transition"] = transition(key.transition).into();
    result
}

struct Fill {
    layer: EntityId,
    locked: bool,
}

pub(super) struct Links {
    fills: Vec<Fill>,
    pins: Vec<(EntityId, u32, usize)>,
}

pub(super) enum Link {
    Fill(EntityId),
    Pin(EntityId, u32, usize),
}

/// One pass over the project, whether inspecting one color or a whole look.
pub(super) fn links(arena: &Arena, mut visit: impl FnMut(EntityId, Link)) {
    for (_, entity) in arena.iter() {
        let layer = entity.id();
        if let Some(id) = palette::link(entity) {
            visit(id, Link::Fill(layer));
        } else if entity.class() == sue_model::class::FOLDER
            && anim::is_animation_folder(arena, layer)
            && let Some(settings) = Pins::read(arena, layer)
        {
            for pin in &settings.pins {
                if let Some(id) = pin.swatch {
                    visit(id, Link::Pin(layer, pin.id, pin.marks.len()));
                }
            }
        }
    }
}

impl Links {
    pub fn read(arena: &Arena, id: EntityId) -> Self {
        let mut fills = Vec::new();
        let mut pins = Vec::new();
        let mut locks = palette::FillLocks::new(arena);
        links(arena, |target, link| {
            if target != id {
                return;
            }
            match link {
                Link::Fill(layer) => fills.push(Fill {
                    layer,
                    locked: locks.locked(layer),
                }),
                Link::Pin(layer, pin, marks) => pins.push((layer, pin, marks)),
            }
        });
        fills.sort_unstable_by_key(|f| f.layer);
        pins.sort_unstable();
        Self { fills, pins }
    }
}

fn usage(arena: &Arena, fill: &Fill) -> Json {
    let id = fill.layer;
    let mut chain = vec![id];
    chain.extend(doc::folders_around(arena, id));
    let cel = chain
        .windows(2)
        .find(|pair| anim::is_animation_folder(arena, pair[1]));
    json!({
        "picture":picture::picture_of(arena,id).map(|id|id.to_string()),
        "layer":id.to_string(),"name":title(arena,id),"locked":fill.locked,
        "mask":doc::mask_of(arena,id).map(|id|id.to_string()),
        "folder":cel.map(|p|p[1].to_string()),"cel":cel.map(|p|p[0].to_string())
    })
}

pub(super) fn inspect(
    arena: &Arena,
    clock: Clock,
    id: EntityId,
    links: &Links,
    args: &Json,
) -> Answer {
    let first = offset(args, "key_offset")?;
    let usage_start = offset(args, "usage_offset")?;
    let pin_start = offset(args, "pin_offset")?;
    let mut result = summary(arena, clock, id, links.fills.len())?;
    context(
        &mut result,
        clock,
        args["action"].as_str().unwrap_or("inspect"),
    );
    result["color_editable"] =
        (result["palette_locked"] == false && !links.fills.iter().any(|f| f.locked)).into();
    let keys = animation::times(arena, id);
    result["next_key_offset"] = json!(next(first, keys.len()));
    result["keys"] = Json::Array(
        keys.skip(first)
            .take(PAGE)
            .map(|time| {
                if let Some(key) = animation::exact(arena, id, time) {
                    return key_value(clock, time, key);
                }
                let mut entry = key_time(clock, time);
                entry["unsupported"] = true.into();
                entry
            })
            .collect(),
    );
    result["usages"] = Json::Array(
        links
            .fills
            .iter()
            .skip(usage_start)
            .take(PAGE)
            .map(|fill| usage(arena, fill))
            .collect(),
    );
    result["next_usage_offset"] = json!(next(usage_start, links.fills.len()));
    result["pin_count"] = links.pins.len().into();
    result["pins"] = Json::Array(
        links
            .pins
            .iter()
            .skip(pin_start)
            .take(PAGE)
            .map(|&(layer, id, n)| {
                json!({
                    "picture":picture::picture_of(arena,layer).map(|id|id.to_string()),
                    "layer":layer.to_string(),"id":id,"mark_count":n
                })
            })
            .collect(),
    );
    result["next_pin_offset"] = json!(next(pin_start, links.pins.len()));
    if let Some(values) = args.get("sample_frames") {
        let frames = values
            .as_array()
            .filter(|v| (1..=64).contains(&v.len()))
            .ok_or("Supply 1 to 64 sample frames.")?;
        let base = palette::color(arena, id).ok_or("Missing swatch.")?;
        let mut samples = Vec::with_capacity(frames.len());
        for value in frames {
            let frame = clock.position(value)?;
            samples.push(sample(arena, id, Clock { frame, ..clock }, base));
        }
        result["samples"] = Json::Array(samples);
    }
    Ok(result)
}
