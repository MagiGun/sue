//! Decode a patch over saved instructions. Never accept an arbitrary ink
//! UUID from a client. Even a correction must resolve to an exposed cel.
use super::*;
use std::collections::HashSet;

pub(super) fn fields(value: &Json, allowed: &[&str]) -> Result<(), String> {
    let object = value.as_object().ok_or("Expected an object.")?;
    if let Some(key) = object.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(format!(
            "Unexpected {key}. Allowed fields are {}.",
            allowed.join(", ")
        ));
    }
    Ok(())
}

pub(super) fn offset(a: &Json, key: &str) -> Result<usize, String> {
    a.get(key).map_or(Ok(0), |n| {
        n.as_u64()
            .and_then(|i| usize::try_from(i).ok())
            .ok_or_else(|| format!("Supply a nonnegative {key}."))
    })
}

pub(super) fn uuid(value: &Json, key: &str) -> Result<EntityId, String> {
    value[key]
        .as_str()
        .and_then(|text| {
            let id = text.parse::<EntityId>().ok()?;
            (!id.is_nil() && id.to_string().eq_ignore_ascii_case(text)).then_some(id)
        })
        .ok_or_else(|| format!("Supply a {key} UUID from list."))
}

fn rgba(value: &Json) -> Result<[u8; 4], String> {
    let message = "Use #RRGGBB or #RRGGBBAA for color.";
    let text = value
        .as_str()
        .and_then(|s| s.strip_prefix('#'))
        .filter(|s| matches!(s.len(), 6 | 8) && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(message)?;
    let n = u32::from_str_radix(text, 16).map_err(|_| message)?;
    Ok(if text.len() == 6 { (n << 8) | 255 } else { n }.to_be_bytes())
}

fn marks(
    folder: &Folder<'_>,
    frames: &RangeInclusive<u32>,
    raw: &Json,
    writing: bool,
) -> Result<Vec<pins::Mark>, String> {
    let Some(values) = raw.get("marks") else {
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .filter(|list| (1..=pins::MAX_DRAWINGS).contains(&list.len()))
        .ok_or("Supply 1 to 512 marks per pin.")?;
    let mut marks = Vec::with_capacity(values.len());
    let mut inks = HashSet::new();
    for value in values {
        fields(value, &["frame", "x", "y"])?;
        let frame = folder.frame(value, "frame")?;
        if !frames.contains(&frame) {
            return Err(format!(
                "Mark at frame {frame} is outside the requested review range."
            ));
        }
        let ink = folder.ink(frame)?;
        if !inks.insert(ink) {
            return Err(format!(
                "Duplicate mark at frame {frame}. Holds and reused cels share one mark per pin."
            ));
        }
        if writing && !range::layer_editable(folder.arena, ink) {
            return Err(format!(
                "The drawing at frame {frame} or an ancestor is locked."
            ));
        }
        let source = doc::raster(folder.arena, ink).ok_or("Missing ink raster.")?;
        let coordinate = |key: &str, bound: u32| {
            value[key]
                .as_f64()
                .filter(|&n| n >= 0. && n < f64::from(bound) && (n as f32) < bound as f32)
                .map(|n| n as f32)
                .ok_or_else(|| {
                    format!("Mark {key} at frame {frame} must be in [0,{bound}) ink pixels.")
                })
        };
        let at = [
            coordinate("x", source.width())?,
            coordinate("y", source.height())?,
        ];
        marks.push(pins::Mark { ink, at });
    }
    Ok(marks)
}

pub(super) fn merge(
    folder: &Folder<'_>,
    frames: &RangeInclusive<u32>,
    saved: &mut pins::Pins,
    a: &Json,
) -> Result<Vec<u32>, String> {
    let Some(values) = a.get("pins") else {
        if saved.pins.is_empty() {
            return Err("No saved pins. Supply pins with marks on exposed frames.".into());
        }
        return Ok(Vec::new());
    };
    let values = values
        .as_array()
        .filter(|list| (1..=pins::MAX_PINS).contains(&list.len()))
        .ok_or("Supply 1 to 64 pin instructions.")?;
    let original = saved.pins.len();
    let mut changed = HashSet::new();
    let mut added = Vec::new();
    let mut palette = None;
    for raw in values {
        fields(raw, &["id", "color", "swatch", "exclude", "marks"])?;
        let id = raw
            .get("id")
            .map(|n| {
                n.as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|&n| n > 0)
                    .ok_or("Use a positive saved pin id.")
            })
            .transpose()?;
        let exclude = raw
            .get("exclude")
            .map(|v| v.as_bool().ok_or("Expected a boolean exclude."))
            .transpose()?;
        let paint = match (raw.get("color"), raw.get("swatch")) {
            (Some(_), Some(_)) => return Err("Supply color or swatch, never both.".into()),
            (Some(c), None) => Some((rgba(c)?, None)),
            (None, Some(_)) => {
                let swatch = uuid(raw, "swatch")?;
                let ids = palette.get_or_insert_with(|| swatches::list(folder.arena));
                let color = pins::project_rgba(folder.arena, swatch)
                    .filter(|_| ids.contains(&swatch))
                    .ok_or("Choose an existing project swatch from list.")?;
                Some((color, Some(swatch)))
            }
            (None, None) => None,
        };
        let updates = marks(folder, frames, raw, a["action"] != "preview")?;
        let pin = if let Some(id) = id {
            if !changed.insert(id) {
                return Err(format!(
                    "Combine all changes to pin {id} in one instruction."
                ));
            }
            let pin = saved.pins[..original]
                .iter_mut()
                .find(|pin| pin.id == id)
                .ok_or_else(|| format!("No saved pin {id} in this folder."))?;
            if exclude.is_none() && paint.is_none() && updates.is_empty() {
                return Err(format!("Supply changes for pin {id}."));
            }
            if let Some((color, link)) = paint {
                pin.color = color;
                pin.swatch = link;
            }
            if let Some(exclude) = exclude {
                pin.exclude = exclude;
            }
            pin
        } else {
            let first = *updates
                .first()
                .ok_or("A new pin needs marks on at least one drawing.")?;
            let exclude = exclude.unwrap_or(false);
            if !exclude && paint.is_none() {
                return Err("Choose a color, swatch or exclude=true for a new pin.".into());
            }
            let (color, swatch) = paint.unwrap_or(([0, 0, 0, 255], None));
            let id = saved
                .add(first, color, swatch, exclude)
                .ok_or("This folder cannot accept more pins.")?;
            added.push(id);
            saved.pins.last_mut().ok_or("Missing newly added pin.")?
        };
        for mark in updates {
            pin.place(mark);
        }
    }
    Ok(added)
}
