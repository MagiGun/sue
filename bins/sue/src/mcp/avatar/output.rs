//! Numerical probes use the native full-resolution renderer, independently
//! of the optional downsampled PNG returned alongside them.
use super::*;
use std::io::Write;

fn samples(a: &Json, [w, h]: [u32; 2]) -> Result<Vec<[u32; 2]>, String> {
    let Some(points) = a.get("samples") else {
        return Ok(Vec::new());
    };
    let points = points
        .as_array()
        .filter(|p| (1..=MAX_SAMPLES).contains(&p.len()))
        .ok_or_else(|| format!("Use 1 to {MAX_SAMPLES} [x,y] samples."))?;
    let coordinate = |v: &Json, limit: u32| {
        v.as_u64()
            .filter(|&n| n < u64::from(limit))
            .map(|n| n as u32)
            .ok_or_else(|| format!("Use integer sample pixels inside the {w} by {h} canvas."))
    };
    points
        .iter()
        .map(|p| {
            let p = p
                .as_array()
                .filter(|p| p.len() == 2)
                .ok_or("Use sample pixels [x,y].")?;
            Ok([coordinate(&p[0], w)?, coordinate(&p[1], h)?])
        })
        .collect()
}

fn image(reply: &mut Json, [w, h]: [u32; 2], pixels: &[u8]) -> Result<(), String> {
    let png = sue_io::encode_png_rgba(w, h, pixels)?;
    reply["size"] = json!([w, h]);
    reply["image_block"] = json!({
        "type":"image","mimeType":"image/png","data":sue_io::publish::base64(&png)
    });
    Ok(())
}

pub(super) fn preview(
    studio: &Studio,
    pose: Pose,
    a: &Json,
    reply: &mut Json,
) -> Result<(), String> {
    let edge = a["edge"].as_u64();
    if edge.is_some_and(|n| !(1..=1024).contains(&n)) || (edge.is_some() && a["image"] == false) {
        return Err(
            "Use preview edge 1 to 1024 to request a PNG. Omit edge for image:false.".into(),
        );
    }
    let include = edge.is_some() || a["image"] == true;
    let size = studio.fitted(edge.unwrap_or(768) as u32);
    let points = samples(a, studio.size())?;
    if !points.is_empty() {
        let full = studio.size();
        let pixels = studio.render(pose, full)?;
        let mut result = Vec::with_capacity(points.len());
        for [x, y] in points {
            let start = (y as usize * full[0] as usize + x as usize) * 4;
            let rgba = pixels
                .get(start..start + 4)
                .ok_or("Missing avatar sample pixels.")?;
            result.push(json!({"point":[x,y],"rgba":rgba}));
        }
        reply["samples"] = Json::Array(result);
        reply["sample_size"] = json!(full);
        if include && size == full {
            return image(reply, size, &pixels);
        }
    }
    if include {
        image(reply, size, &studio.render(pose, size)?)?;
    }
    Ok(())
}

pub(super) fn publish(session: &mut Session, a: &Json, cache: &mut Option<Studio>) -> Answer {
    fields(
        a,
        &[
            "action",
            "picture",
            "name",
            "edge",
            "include_expressions",
            "inochi_live",
            "inochi_texture",
            "vrm_author",
            "vrm_commercial",
            "vrm_springs",
            "vrm_user",
            "pose",
            "quick",
            "recall",
            "perform",
            "frame",
        ],
    )?;
    let name = files::filename(
        a["name"]
            .as_str()
            .ok_or("Choose a new workspace filename with its extension.")?,
    )?;
    let format = Format::for_filename(name).ok_or(
        "Choose a file extension from sue_avatar list, including .item.zip, .motion.veado or .cubism.zip."
    )?;
    if format != Format::Vrm
        && (a.get("vrm_author").is_some()
            || a.get("vrm_commercial").is_some()
            || a.get("vrm_springs").is_some()
            || a.get("vrm_user").is_some())
    {
        return Err(
            "Only a .vrm portrait accepts vrm_author, vrm_user, vrm_commercial or vrm_springs."
                .into(),
        );
    }
    if format != Format::Inochi
        && (a.get("inochi_live").is_some() || a.get("inochi_texture").is_some())
    {
        return Err("Only .inp accepts inochi_live and inochi_texture.".into());
    }
    let mut inochi = avatar::inp::Options::default();
    if let Some(v) = a.get("inochi_texture") {
        inochi.texture_edge = v
            .as_u64()
            .filter(|v| (64..=8192).contains(v))
            .ok_or("Use a maximum texture edge between 64 and 8192 pixels.")?
            as u32;
    }
    if let Some(v) = a.get("inochi_live") {
        inochi.live_expressions = v.as_bool().ok_or("Use true or false for inochi_live.")?;
    }
    let vrm = avatar::VrmOptions {
        user: match a.get("vrm_user") {
            None => avatar::VrmUser::default(),
            Some(id) => avatar::VrmUser::ALL
                .into_iter()
                .find(|u| id == u.id())
                .ok_or("Choose a vrm_user from sue_avatar list.")?,
        },
        author: a
            .get("vrm_author")
            .map(|v| v.as_str().ok_or("Use text for vrm_author."))
            .transpose()?
            .unwrap_or_default()
            .into(),
        commercial: a
            .get("vrm_commercial")
            .map(|v| v.as_bool().ok_or("Use true or false for vrm_commercial."))
            .transpose()?
            .unwrap_or(false),
        springs: a
            .get("vrm_springs")
            .map(|v| v.as_bool().ok_or("Use true or false for vrm_springs."))
            .transpose()?
            .unwrap_or(true),
    };
    vrm.credit()?;
    if a.get("frame").is_some() && format != Format::Png {
        return Err("A single frame can only be exported as .png.".into());
    }
    if !format.raster() && (a.get("edge").is_some() || take::overrides(a)) {
        return Err(
            "Only image and PNGtuber outputs use pose overrides or edge. A rig exports at canvas size."
                .into(),
        );
    }
    if format != Format::Mini && a.get("include_expressions").is_some() {
        return Err(
            "Use include_expressions only with .veado. HTML includes all saved expressions.".into(),
        );
    }
    if session.workspace.join(name).try_exists().map_err(err)? {
        return Err("Choose a new output filename in the workspace.".into());
    }
    let page = session.active_picture()?;
    let edge = a["edge"].as_u64().unwrap_or(0) as u32;
    let include = a["include_expressions"] == true;
    let (bytes, mut reply) = session.context(|cx| -> Result<_, String> {
        let arena = cx.arena();
        let mut model = Draft::open(arena, page, a)?;
        let keyed_item = format.sequence() && !model.rig.take.is_empty();
        if keyed_item && take::overrides(a) {
            return Err(
                "This animation uses saved take keys. Omit pose overrides or edit the keys first."
                    .into(),
            );
        }
        model.pose(a)?;
        model.sample_frame(a)?;
        let mut studio = model.capture(arena, cache.take())?;
        let rig = &model.rig;
        let extras = if include { rig.expressions.len() } else { 0 };
        let size = studio.export_size(rig, format, edge, include);
        let mut reply = json!({
            "action":"export","picture":page.to_string(),"saved":model.saved,
            "format":format.extension(),"size":size,"mesh_count":studio.parts().len(),
            "empty_count":studio.empty().len(),
            "normal_only_count":studio.parts().iter().filter(|p|p.normal_only).count()
        });
        if format.raster() && !keyed_item {
            reply["pose"] = report::pose(rig.pose);
        }
        if let Some(frame) = a.get("frame") {
            reply["frame"] = frame.clone();
        }
        if format.sequence() || format == Format::CubismMotion {
            reply["fps"] = rig.take.fps().into();
            reply["frame_count"] = rig.take.frames().into();
            reply["source"] = if rig.take.is_empty() { "idle" } else { "take" }.into();
        }
        if matches!(format, Format::Browser | Format::CubismMotion) || include {
            reply["expressions"] = report::names(rig);
        }
        if matches!(format, Format::Mini | Format::MiniMotion) {
            reply["state_count"] = (extras + 1).into();
        }
        if format == Format::States {
            reply["images"] = json!(avatar::State::ALL.map(avatar::State::filename));
        }
        let bytes = if format == Format::Inochi {
            let textures = inochi.textures(&studio);
            reply["inochi"] = json!({
                "clips":inochi.clips(rig), "live_count":inochi.live_count(rig),
                "largest_texture":textures.longest, "reduced_count":textures.reduced,
                "texture_bytes":textures.pixels * 4,
            });
            avatar::inp::session(&studio, rig, inochi)?
        } else if format == Format::Vrm {
            let file = studio.vrm(rig, &vrm)?;
            let absent = [
                "A",
                "I",
                "U",
                "E",
                "O",
                "Blink_L",
                "Blink_R",
                "LookLeft",
                "LookRight",
                "LookUp",
                "LookDown",
                "Brows up",
                "Brows down",
            ]
            .into_iter()
            .filter(|id| !file.groups.iter().any(|g| g == id))
            .collect::<Vec<_>>();
            reply["vrm"] = json!({
                "version":"0.0","view":"front_bust","author":vrm.credit()?,
                "commercial":vrm.commercial,"use":vrm.user.id(),"redistribution":false,
                "springs":file.springs,"atlas":file.atlas,"reduced":file.reduced,
                "expressions":file.groups,"missing_tracking":absent
            });
            file.bytes
        } else {
            studio.export(rig, format, edge, include)?
        };
        *cache = Some(studio);
        Ok((bytes, reply))
    })?;
    // The early existence check avoids a wasted render. publish creates
    // exclusively so competing writers still cannot replace a file.
    let published = session.publish(name, |out| out.write_all(&bytes))?;
    reply["file"] = published["file"].clone();
    reply["bytes"] = published["bytes"].clone();
    Ok(reply)
}
