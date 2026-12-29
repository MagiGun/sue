//! Pixel probes and PNG output share the same projection. Keep probes in
//! native picture coordinates even when the caller asks for a thumbnail.
use super::super::super::document;
use super::*;
use sue_paint::timelapse;

fn points(raw: Option<&Value>, size: [u32; 2]) -> Result<Vec<[u32; 2]>, String> {
    let Some(points) = raw else {
        return Ok(Vec::new());
    };
    let points = points
        .as_array()
        .filter(|list| (1..=input::MAX_POINTS).contains(&list.len()))
        .ok_or_else(|| format!("Use 1 to {} picture pixel coordinates.", input::MAX_POINTS))?;
    points
        .iter()
        .map(|raw| {
            let p = raw
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or("Use [x,y] for each picture pixel.")?;
            let axis = |i: usize| {
                p[i].as_u64()
                    .filter(|&n| n < u64::from(size[i]))
                    .map(|n| n as u32)
                    .ok_or("Choose an integer pixel inside the picture.")
            };
            Ok([axis(0)?, axis(1)?])
        })
        .collect()
}

pub(super) fn render(
    arena: &Arena,
    pic: EntityId,
    camera: &Entity,
    frame: u32,
    light: Light,
    args: &Value,
    reply: &mut Value,
) -> Result<(), String> {
    if args.get("side").is_none() && args.get("points").is_none() {
        return Ok(());
    }
    let size = picture::size(arena.get_by_id(pic).map_err(|_| "Missing picture.")?)
        .ok_or("Missing picture size.")?;
    let points = points(args.get("points"), size)?;
    let side = match args.get("side") {
        None => None,
        Some(value) => Some(
            value
                .as_u64()
                .filter(|&n| (1..=u64::from(input::SIDE)).contains(&n))
                .ok_or_else(|| format!("Use a preview side from 1 to {}.", input::SIDE))?
                as u32,
        ),
    };
    // World projection uses a full-size buffer before any reduction.
    if u64::from(size[0]) * u64::from(size[1]) > 8_388_608 {
        return Err("This camera exceeds the proof pixel limit. Omit points and side for light settings alone.".into());
    }
    let id = camera.id();
    let mut shot = setup::frame_view(arena, pic, frame, None, None).unwrap_or_default();
    document::surface_budget(arena, pic, size, Some(&shot))?;
    let view = shot.view_3d(id).unwrap_or_else(|| View3D::of(camera));
    // For an unchanged request, leave the frame untouched. This also
    // provides an independent comparison after a key is committed.
    if args.get("lighting").is_some() {
        shot.world_lights.push((id, light));
    }
    let tile = world::render(arena, pic, id, &view, size, Some(&shot), false)
        .ok_or("Cannot render this World camera.")?;
    let bytes = tile
        .bytes()
        .filter(|pixels| pixels.len() == (size[0] * size[1] * 4) as usize)
        .ok_or("Expected a full RGBA camera proof.")?;
    if !points.is_empty() {
        reply["pixels"] = Value::Array(
            points
                .into_iter()
                .map(|[x, y]| {
                    let i = ((y * size[0] + x) * 4) as usize;
                    json!({"at":[x,y],"rgba":&bytes[i..i+4]})
                })
                .collect(),
        );
    }
    if let Some(side) = side {
        let fitted = timelapse::fit(size, side);
        let reduced;
        let rgba = if fitted == size {
            bytes
        } else {
            reduced = doc::resize_rgba(bytes, size, fitted);
            reduced.as_slice()
        };
        let png = sue_io::encode_png_rgba(fitted[0], fitted[1], rgba)?;
        if png.len() > 6 * 1024 * 1024 {
            return Err("Image exceeds the inline limit. Reduce side.".into());
        }
        reply["size"] = json!(fitted);
        reply["image_block"] =
            json!({"type":"image","mimeType":"image/png","data":sue_io::publish::base64(&png)});
    }
    Ok(())
}
