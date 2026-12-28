//! The same proposed layer stack as the All Layers review. A request can
//! read it as a few colors without paying to encode or transmit an image.

use super::*;
use sue_paint::composite;

const POINTS: usize = 64;

pub(super) fn report(
    folder: &Folder<'_>,
    review: &pins::Review,
    range: RangeInclusive<u32>,
    a: &Json,
) -> Answer {
    let frame = folder.frame(a, "frame")?;
    if !range.contains(&frame) {
        return Err("Select a frame within the paint range.".into());
    }
    let side = match a.get("side") {
        None => 1024,
        Some(n) => n
            .as_u64()
            .filter(|n| (16..=1024).contains(n))
            .ok_or("Use a proof side of 16 to 1024 pixels.")? as u32,
    };
    let image = match a.get("image") {
        None => false,
        Some(v) => v.as_bool().ok_or("Use true or false for image.")?,
    };
    let points = match a.get("samples") {
        None => &[][..],
        Some(v) => v
            .as_array()
            .filter(|p| (1..=POINTS).contains(&p.len()))
            .ok_or("Use 1 to 64 sample points.")?
            .as_slice(),
    };
    if !image && points.is_empty() {
        return Err("Provide sample points or request an image.".into());
    }

    let arena = folder.arena;
    let picture = folder.page;
    let size =
        picture::size(arena.get_by_id(picture).map_err(err)?).ok_or("Missing picture size.")?;
    let samples = points
        .iter()
        .map(|v| {
            let p = v
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or("Use [x,y] for each point.")?;
            let axis = |i: usize| {
                p[i].as_u64()
                    .filter(|&n| n < u64::from(size[i]))
                    .map(|n| n as u32)
                    .ok_or("A sample is outside the picture. Use integer pixel coordinates.")
            };
            Ok::<_, &str>([axis(0)?, axis(1)?])
        })
        .collect::<Result<Vec<_>, _>>()?;
    let exposed = anim::cel_at(folder.track, folder.rate, frame);
    let drawing = if exposed.is_some() {
        let ink = folder.ink(frame)?;
        Some(
            review
                .drawings()
                .iter()
                .find(|d| d.ink == ink)
                .ok_or("The drawing was skipped during review.")?,
        )
    } else {
        None
    };
    let (rgba, [w, h]) = match drawing {
        Some(d) => {
            composite::preview_auto_paint_at(arena, picture, d, review.pins(), frame, [side; 2])
        }
        None => anim::frame_view(arena, picture, frame, None, Some(false))
            .and_then(|view| composite::preview_frame(arena, picture, [side; 2], &view, None)),
    }
    .ok_or("This exposure cannot be previewed in context. Review targets with preview.")?;
    let project = |v: u32, canvas: u32, proof: u32| {
        (((2 * u64::from(v) + 1) * u64::from(proof) / (2 * u64::from(canvas))) as u32)
            .min(proof - 1)
    };
    let samples = samples
        .into_iter()
        .map(|[x, y]| {
            let sx = project(x, size[0], w);
            let sy = project(y, size[1], h);
            let start = ((sy * w + sx) * 4) as usize;
            json!({"x":x,"y":y,"proof_pixel":[sx,sy],"rgba":&rgba[start..start+4]})
        })
        .collect::<Vec<_>>();
    let mut result = json!({
        "action":"proof","layer":folder.layer.to_string(),"frame":frame,
        "ink":drawing.map(|d|d.ink.to_string()),"drawing_frame":drawing.map(|d|d.frame),
        "uncertain":drawing.is_some_and(pins::Drawing::uncertain),"camera":false,"paper":true,
        "picture_size":size,"size":[w,h],"reduced":([w,h]!=size),"samples":samples,
    });
    if image {
        let bytes = sue_io::encode_png_rgba(w, h, &rgba)?;
        result["image_block"] =
            json!({"type":"image","mimeType":"image/png","data":sue_io::publish::base64(&bytes)});
    }
    Ok(result)
}
