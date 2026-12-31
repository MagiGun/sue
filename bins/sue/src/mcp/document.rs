//! Narrow data tools complement the general registry. Never put an
//! arena copy or an encoded document in the protocol state.
mod exposures;
mod mapping;
mod probe;
pub(super) use probe::surface_budget;
mod shading;
use super::*;
use std::io::Write;
use sue_model::picture;
use sue_paint::{anim, composite, doc, three};
use sue_wm::ArenaEdit;

pub(super) fn canvas_tool() -> Tool {
    tool(
        "sue_canvas",
        "Create a picture or add a raster layer (both return its ID in layer), apply or adjust Shading Assist by layer UUID, or shade neighboring flat colors together or add a timeline to a still. Use ramp with color to read the colors a painter would shade it with. Use seek with frame to stop and move the displayed playhead. Use exposures to list animation folders, then with layer to list held drawings. move_exposure shifts a single assignment inside its allowed range. For a ready-to-draw world use sue_action kind template with id world.",
        json!({
            "action":{"enum":["new","layer","timeline","shade","ramp","seek","exposures","move_exposure"]},"name":{"type":"string"},
            "width":{"type":"integer","minimum":1,"maximum":8192},"height":{"type":"integer","minimum":1,"maximum":8192},
            "transparent":{"type":"boolean"},
            "color_depth":{"enum":[8,16],"description":"Bits a channel of a new picture. Defaults to 8."},
            "fps":{"type":"number","minimum":1,"maximum":120,"description":"Timeline only. Whole fps or 23.976, 29.97, 59.94. Defaults to 24. Use rate for another exact fraction."},
            "rate":rates::schema(),
        "layer":{"type":"string","description":"Source, generated shadow or isolated Normal folder UUID for shade or animation folder UUID for exposures and move_exposure."},
            "layers":{"type":"array","items":{"type":"string"},"minItems":2,"maxItems":128,"description":"Neighboring flat raster layer UUIDs to light as a group. Omit layer."},
            "keep_previous":{"type":"boolean","description":"Add a variation and hide the previous shadow. Required to preserve hand-painted shadow edits."},
            "offset":{"type":"integer","minimum":0,"description":"Page offset returned by exposures."},
            "frame":{"type":"integer","minimum":0,"description":"Zero-based position for seek or exposure start for move_exposure."},
            "to_frame":{"type":"integer","minimum":0,"description":"Exact new zero-based start without crossing or replacing another assignment."},
        "angle":{"type":"number","minimum":0,"maximum":360,"description":"Degrees clockwise to the light from the right. Upper left is 225."},
        "elevation":{"type":"number","minimum":0,"maximum":90},"reach":{"type":"number","minimum":1,"maximum":2048},
        "strength":{"type":"number","minimum":0,"maximum":1},"detail":{"type":"number","minimum":0,"maximum":1},
        "regions":{"type":"boolean"},"bands":{"type":"integer","minimum":0,"maximum":8,"description":"0 for smooth shading."},
        "color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$","description":"One shadow color for shade, or the base color of ramp."},
        "ramp":{"description":"Shadow colors worked out from each flat color instead of one color. A name, or light (-1 cool to 1 warm), turn (degrees the shadow's hue turns) and depth.","anyOf":[
            {"enum":["skin","hair","cloth","metal","leaves"]},
            {"type":"object","properties":{"start":{"enum":["skin","hair","cloth","metal","leaves"]},
                "light":{"type":"number","minimum":-1,"maximum":1},"turn":{"type":"number","minimum":0,"maximum":90},
                "depth":{"type":"number","minimum":0,"maximum":1}},"additionalProperties":false}]},
        "steps":{"type":"integer","minimum":0,"maximum":8,"description":"Ramp only. 0 for the six named tones, or 2 to 8 flat colors."},
            "frames":{"type":"integer","minimum":1,"maximum":100000}
        }),
        &["action"],
        Session::canvas,
    )
}

pub(super) fn preview_tool() -> Tool {
    tool(
        "sue_preview",
        "Return a PNG image or export a new PNG by name. Set paper=false to keep transparency, including with side. Stills need no timeline. Canvas defaults to frame zero. Layer reads raw raster pixels by UUID or unique exact name. Window captures the current UI (GPU required).",
        json!({
            "source":{"enum":["canvas","layer","window"]},"frame":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "layer":{"type":"string"},"side":{"type":"integer","minimum":16,"maximum":4096,"description":"Limit longest edge of canvas proof. With paper=true, show transparent areas on a checkerboard or white."},"name":{"type":"string","description":"New .png output name in the workspace. Omit for image content."},
            "paper":{"type":"boolean","default":true,"description":"Include paper when visible. Use false to export a transparent still or frame."}
        }),
        &[],
        Session::preview,
    )
}

pub(super) fn inspect_tool() -> Tool {
    let pixel = json!({"type":"integer","minimum":0,"maximum":u32::MAX});
    tool(
        "sue_inspect",
        "Read pixels as JSON without an image. Reports RGBA8 samples, nontransparent bounds, coverage (fraction with alpha > 0), mean alpha (0 to 1), isolated clear pixels and a summary palette. Coordinates start at the source's top left (0,0), right and down. Use paper=false to check artwork on transparency. Use a small crop for quick checks.",
        json!({
            "source":{"enum":["canvas","layer","window"],"default":"canvas","description":"Composited picture, raw layer before transforms and blending, or Sue's current UI (GPU only)."},
            "frame":{"type":"integer","minimum":0,"maximum":u32::MAX,"description":"Canvas only. Zero-based frame, defaulting to the current playhead or zero for a still."},
            "paper":{"type":"boolean","default":true,"description":"Include visible paper layers on the canvas."},
            "layer":{"type":"string","description":"Required with source=layer. Raster UUID or unique exact name. Use local layer pixels as in sue_ink."},
            "crop":{"type":"array","minItems":4,"maxItems":4,"items":pixel,"description":"[x0,y0,x1,y1] with exclusive right and bottom. Defaults to the whole source. Limit 16777216 pixels."},
            "samples":{"type":"array","maxItems":probe::MAX_SAMPLES,"items":{"type":"array","minItems":2,"maxItems":2,"items":pixel},"description":"Absolute [x,y] points inside the crop, in source pixels. Returns straight RGBA bytes (0 to 255) in request order. Float rasters round to RGBA8 as in sue_preview."},
            "samples_only":{"type":"boolean","description":"Request only the listed pixels, without coverage, bounds, palette or grid. Supply nonempty samples and omit grid."},
            "grid":{"type":"integer","minimum":1,"maximum":probe::MAX_GRID,"description":"Optional longest grid side in cells. Returns aspect-preserving brightness and alpha rows with a legend."}
        }),
        &[],
        Session::inspect,
    )
}

pub(super) fn picture_frame(
    arena: &sue_core::Arena,
    pic: EntityId,
    args: &Json,
    default: u32,
) -> Result<u32, String> {
    let frame = match args.get("frame") {
        Some(value) => value
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or("Invalid frame.")?,
        None => default,
    };
    let frames = anim::timeline(arena, pic).map_or(1, |_| anim::length(arena, pic));
    if frame >= frames {
        return Err("Frame outside the picture timeline. Use zero for a still.".into());
    }
    Ok(frame)
}

impl Session {
    pub(super) fn state(&mut self, a: &Json) -> Answer {
        let mut status = json!({"viewport":self.viewport,"applet":self.runtime.shell.page().map(AppletId::as_str),
            "window_capture":self.painter.textures.is_some(),
            "project_revision":self.runtime.engine.world.arena.revision(),
            "undo_steps":self.runtime.engine.history.depth()});
        if let Ok(pic) = self.picture() {
            let arena = &self.runtime.engine.world.arena;
            let entity = arena.get_by_id(pic).map_err(err)?;
            status["picture"] = pic.to_string().into();
            status["name"] = entity.name().into();
            status["size"] = json!(picture::size(entity));
            status["color_depth"] = if picture::is_deep(entity) { 16 } else { 8 }.into();
            if let Some(seq) = anim::timeline(arena, pic) {
                let frames = anim::length(arena, pic);
                let settings = anim::setup::Settings::of(arena, pic);
                status["timeline"] = json!({"frames":frames,"fps":seq.rate.as_f64(),"tracks":seq.tracks.len(),"playback":settings.range(frames),"cel_tracks":anim::folders(seq).len(),"scene":settings.scene,"shot":settings.shot,"division":settings.division,"output_frame":anim::setup::OutputFrame::of(arena,pic).map(|r|r.rect())});
                status["timeline"]["rate"] = json!(rates::pair(seq.rate));
            }
            if let Some(applet) = self.runtime.applets.get(&self.paint) {
                status["active_layer"] = json!(
                    applet
                        .active_item()
                        .filter(|&id| picture::picture_of(arena, id) == Some(pic))
                        .map(|id| id.to_string())
                );
                if let Some(cursor) = applet.playhead(arena) {
                    status["timeline"]["frame"] = cursor.frame.into();
                    status["timeline"]["playing"] = cursor.playing.into();
                    status["timeline"]["enabled"] = cursor.enabled.into();
                }
            }
            let layers = doc::layers(arena, pic);
            status["layer_count"] = layers.len().into();
            let start = a["offset"]
                .as_u64()
                .unwrap_or_default()
                .min(layers.len() as u64) as usize;
            let end = (start + 80).min(layers.len());
            status["layers"]=Json::Array(layers[start..end].iter().map(|l|json!({
                "id":l.id.to_string(),"name":l.name,"kind":format!("{:?}",l.kind),"visible":l.style.visible,
                "locked":l.locked,"opacity":l.style.opacity,"blend":l.style.blend.name(),"world_camera":three::world::is_world(arena,l.id),
                "world":three::world::owner(arena,l.id).map(|id|id.to_string())
            })).collect());
            if let Some(rows) = status["layers"].as_array_mut() {
                for (row, layer) in rows.iter_mut().zip(&layers[start..end]) {
                    row["folder"] = json!(doc::folder_of(arena, layer.id).map(|id| id.to_string()));
                    row["clip"] = layer.style.clip.into();
                    if let Some(mask) = doc::mask_of(arena, layer.id) {
                        row["mask"] = mask.to_string().into();
                        row["mask_enabled"] = doc::mask_on(arena, layer.id).into();
                        row["mask_linked"] = doc::mask_linked(arena, layer.id).into();
                    }
                    if let Some((id, light)) = arena
                        .get_by_id(layer.id)
                        .ok()
                        .and_then(sue_paint::shading::layer::link)
                    {
                        row["light"] = shading::lighting(light);
                        row["light_source"] = id.to_string().into();
                    }
                }
            }
            if end < layers.len() {
                status["next_offset"] = end.into();
            }
            if let Err(reason) = self.canvas_mapping(&mut status, pic) {
                status["canvas_unavailable"] = reason.into();
            }
        }
        Ok(status)
    }

    fn canvas(&mut self, a: &Json) -> Answer {
        if a["action"] != "timeline" && (a.get("rate").is_some() || a.get("fps").is_some()) {
            return Err("Use fps or rate when creating a timeline.".into());
        }
        let name = a["name"].as_str().unwrap_or("Drawing");
        files::filename(name)?;
        match a["action"].as_str() {
            Some("seek") => return self.seek(a),
            Some("exposures" | "move_exposure") => return self.exposures(a),
            Some("new") => {
                let width = a["width"].as_u64().unwrap_or(1280) as u32;
                let height = a["height"].as_u64().unwrap_or(720) as u32;
                if width * height > 16_777_216 {
                    return Err("Limit agent canvases to 16 megapixels.".into());
                }
                let mut spec = doc::NewPicture {
                    name: name.into(),
                    width,
                    height,
                    deep: a["color_depth"] == 16,
                    ..Default::default()
                };
                if a["transparent"] == true {
                    spec.paper = None;
                }
                let (edit, id) = doc::create(&spec)?;
                self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
                self.request(ShellRequest::OpenIn {
                    applet: self.paint.clone(),
                    entity: id,
                });
                if self.picture() != Ok(id) {
                    return Err("The new canvas could not take focus.".into());
                }
                let mut result = self.state(&json!({}))?;
                result["layer"] = result["active_layer"].clone();
                return Ok(result);
            }
            Some("shade") => return self.shade(a),
            Some("ramp") => return shading::ramp(a),
            Some("layer") => {
                let pic = self.picture()?;
                let (spawn, layer) = doc::add_raster_layer(
                    &self.runtime.engine.world.arena,
                    pic,
                    None,
                    name.to_owned(),
                    None,
                )?;
                let edit = doc::Edit::new(name).then(spawn);
                let edit = anim::setup::with_layer_track(
                    &self.runtime.engine.world.arena,
                    pic,
                    layer,
                    edit,
                );
                self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
                self.frames(3);
                return Ok(json!({"layer":layer.to_string()}));
            }
            Some("timeline") => {
                let pic = self.picture()?;
                let arena = &self.runtime.engine.world.arena;
                if anim::timeline(arena, pic).is_some() {
                    return Err("This picture already has a timeline.".into());
                }
                let rate = rates::read(a, 120)?.unwrap_or(sue_core::Rate::FPS_24);
                let edit = anim::setup::create_timeline_at_rate(
                    arena,
                    pic,
                    rate,
                    a["frames"].as_u64().unwrap_or(96) as u32,
                    &anim::setup::Settings::named(name),
                );
                self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
                self.frames(3);
            }
            _ => return Err("Unknown canvas action.".into()),
        }
        self.state(&json!({}))
    }

    fn preview(&mut self, a: &Json) -> Answer {
        let kind = a["source"].as_str().unwrap_or("canvas");
        // A file keeps all of a 16-bit picture; to look at, 8 bits do.
        let png = |mut tile: sue_core::RasterTile2D| {
            if a["name"].as_str().is_none() {
                tile.set_deep(false);
            }
            sue_io::encode_png(&tile)
        };
        let bytes = if kind == "window" {
            self.screen()?
        } else {
            let pic = self.picture()?;
            let arena = &self.runtime.engine.world.arena;
            if kind == "layer" {
                let key = a["layer"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Supply a layer UUID or exact name.")?;
                let id = probe::layer_id(arena, pic, key)?;
                png(doc::raster(arena, id)
                    .ok_or("Select a raster or exposed cel.")?
                    .clone())?
            } else {
                let frame = picture_frame(arena, pic, a, 0)?;
                let view = anim::frame_view(arena, pic, frame, None, Some(true));
                let options = composite::RenderOptions {
                    paper: a["paper"].as_bool().unwrap_or(true),
                    drafts: false,
                };
                if let Some(side) = a["side"].as_u64()
                    && !options.paper
                {
                    let tile = composite::sampled_view(
                        arena,
                        pic,
                        side as u32,
                        options,
                        view.as_ref(),
                        || false,
                    )
                    .ok_or("Unable to preview the canvas.")?;
                    png(tile)?
                } else if let Some(side) = a["side"].as_u64() {
                    let size = [side as u32; 2];
                    let (pixels, [w, h]) = match view {
                        Some(frame) => composite::preview_frame(arena, pic, size, &frame, None),
                        None => composite::preview(arena, pic, size),
                    }
                    .ok_or("Unable to preview the canvas.")?;
                    sue_io::encode_png_rgba(w, h, &pixels)?
                } else {
                    let size =
                        picture::size(arena.get_by_id(pic).map_err(err)?).ok_or("Missing size")?;
                    if u64::from(size[0]) * u64::from(size[1]) > 33_554_432 {
                        return Err("Use side for large pictures.".into());
                    }
                    png(composite::flatten_view(arena, pic, options, view.as_ref())
                        .ok_or("Could not render the canvas.")?)?
                }
            }
        };
        if let Some(file) = a["name"].as_str() {
            if !file.to_lowercase().ends_with(".png") {
                return Err("Use a .png output name.".into());
            }
            return self.publish(file, |out| out.write_all(&bytes));
        }
        if bytes.len() > 6 * 1024 * 1024 {
            return Err("Image exceeds inline limit. Supply a PNG name or reduce side.".into());
        }
        Ok(
            json!({"source":kind,"image_block":{"type":"image","mimeType":"image/png","data":sue_io::publish::base64(&bytes)}}),
        )
    }
}
