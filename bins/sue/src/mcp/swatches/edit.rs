//! Prepare an entire operation before touching the shared palette history.
use super::*;

fn name(args: &Json) -> Result<&str, String> {
    args["name"]
        .as_str()
        .filter(|s| !s.contains(char::is_control))
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 128)
        .ok_or_else(|| "Supply a printable name with 1 to 128 characters.".into())
}

fn parse(args: &Json, alpha: f32) -> Result<Color, String> {
    let message = "Use a straight sRGB color in #RRGGBB or #RRGGBBAA format.";
    let digits = args["color"]
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| matches!(s.len(), 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(message)?;
    let [r, g, b] = color::parse_hex(&digits[..6]).ok_or(message)?;
    let mut color = Color::srgb8(r, g, b);
    color.alpha = if digits.len() == 8 {
        f32::from(u8::from_str_radix(&digits[6..], 16).map_err(|_| message)?) / 255.
    } else {
        alpha
    };
    if !(0.0..=1.).contains(&color.alpha) {
        return Err("This color has an invalid opacity.".into());
    }
    Ok(color)
}

fn named(entry: &Json) -> Result<(String, Color), String> {
    fields(entry, &["name", "color"])?;
    Ok((name(entry)?.to_owned(), parse(entry, 1.)?))
}

pub(super) fn add(arena: &Arena, args: &Json) -> Result<(doc::Edit, Vec<EntityId>), String> {
    let entries = args["colors"]
        .as_array()
        .filter(|v| (1..=PAGE).contains(&v.len()))
        .ok_or("Add 1 to 32 named colors.")?;
    let mut colors = Vec::with_capacity(entries.len());
    for (i, entry) in entries.iter().enumerate() {
        colors.push(named(entry).map_err(|e| format!("Color {i}. {e}"))?);
    }
    palette::add(arena, &colors).ok_or_else(|| "No colors to add.".into())
}

pub(super) struct Request {
    pub edit: doc::Edit,
    pub at: Clock,
    pub previous: Json,
}

pub(super) fn prepare(
    arena: &Arena,
    clock: Clock,
    id: EntityId,
    action: &str,
    args: &Json,
) -> Result<Request, String> {
    // Paint validates the palette and all linked artwork atomically when
    // applying this edit, including replay through project undo or redo.
    let mut at = clock;
    let (edit, previous) = match action {
        "rename" => {
            let old = arena.get_by_id(id).map_err(err)?.name();
            (
                palette::rename(arena, id, name(args)?),
                json!({"name":old.chars().take(128).collect::<String>()}),
            )
        }
        "recolor" => {
            let base = palette::color(arena, id).ok_or("Missing swatch.")?;
            let value = parse(args, base.alpha)?.to_space(base.space);
            (
                palette::recolor(arena, id, value),
                report::color_value(base),
            )
        }
        _ => {
            if args.get("frame").is_none() {
                return Err("Supply an exact zero-based frame.".into());
            }
            let time = clock
                .time()
                .ok_or("Open a picture with an animation timeline to edit color keys.")?;
            let current = animation::exact(arena, id, time);
            let previous = current.map_or(Json::Null, |key| report::key_value(clock, time, key));
            let edit = match action {
                "key" => put(arena, id, time, current, args)?,
                "unkey" => {
                    current.ok_or("No complete color key at this exact frame.")?;
                    animation::remove(arena, id, time)
                }
                "move_key" | "copy_key" => {
                    current.ok_or("Select an exact color key as the source.")?;
                    at.frame = clock.position(&args["to_frame"])?;
                    let to = at.time().ok_or("Missing timeline.")?;
                    let edit = animation::retime(arena, id, time, to, action == "copy_key")
                        .ok_or("Choose a different frame with no existing color key.")?;
                    Some(edit)
                }
                _ => return Err("Unknown color key operation.".into()),
            };
            (edit, previous)
        }
    };
    Ok(Request {
        edit: edit.ok_or("The swatch would not change.")?,
        at,
        previous,
    })
}

pub(super) fn transition(args: &Json, default: Transition) -> Result<Transition, String> {
    match args["transition"].as_str() {
        Some("linear") => Ok(Transition::Linear),
        Some("hold") => Ok(Transition::Hold),
        None => Ok(default),
        _ => Err("Choose hold or linear.".into()),
    }
}

fn put(
    arena: &Arena,
    id: EntityId,
    time: Time,
    current: Option<ColorKey>,
    args: &Json,
) -> Result<Option<doc::Edit>, String> {
    let replace = args.get("replace").map_or(Ok(false), |v| {
        v.as_bool().ok_or("Use a boolean for replace.")
    })?;
    if current.is_some() && !replace {
        return Err("A key already exists here. Inspect it and confirm with replace=true.".into());
    }
    if current.is_none() {
        if replace {
            return Err("No complete key at this exact frame to replace.".into());
        }
        if animation::occupied(arena, id, time) {
            return Err("This time has a partial or unsupported color key.".into());
        }
    }
    let transition = transition(args, current.map_or(Transition::Hold, |k| k.transition))?;
    let alpha = animation::sample(arena, id, time)
        .ok_or("Missing swatch.")?
        .alpha;
    let color = parse(args, alpha)?;
    Ok(animation::put(
        arena,
        id,
        time,
        ColorKey { color, transition },
    ))
}
