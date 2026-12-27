//! Narrow data tools complement the general registry. Never put an
//! arena copy or an encoded document in the protocol state.
mod exposures;
mod shading;
use super::*;
use std::io::Write;
use sue_model::picture;
use sue_paint::{anim, composite, doc, three};
use sue_wm::ArenaEdit;

pub(super) fn canvas_tool() -> Tool {
    tool(
        "sue_canvas",
        "Create a custom picture, add a raster layer, apply or adjust Shading Assist by layer UUID, or shade neighboring flat colors together or add a timeline to a still. Use seek with frame to stop and move the displayed playhead. Use exposures to list animation folders, then with layer to list held drawings. move_exposure shifts a single assignment inside its allowed range. For a ready-to-draw world use sue_action kind template with id world.",
        json!({
            "action":{"enum":["new","layer","timeline","shade","seek","exposures","move_exposure"]},"name":{"type":"string"},
            "width":{"type":"integer","minimum":1,"maximum":8192},"height":{"type":"integer","minimum":1,"maximum":8192},
            "transparent":{"type":"boolean"},"fps":{"type":"integer","minimum":1,"maximum":120},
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
        "color":{"type":"string","pattern":"^#[0-9a-fA-F]{6}$"},
            "frames":{"type":"integer","minimum":1,"maximum":100000}
        }),
        &["action"],
        Session::canvas,
    )
}

pub(super) fn preview_tool() -> Tool {
    tool(
        "sue_preview",
        "Return PNG image content, or publish a new PNG by name. Canvas samples frame zero unless given a frame. Layer reads raw source pixels. Window captures the current UI (GPU required). Use side for a smaller white-background canvas proof.",
        json!({
            "source":{"enum":["canvas","layer","window"]},"frame":{"type":"integer","minimum":0,"maximum":u32::MAX},
            "layer":{"type":"string"},"side":{"type":"integer","minimum":16,"maximum":4096},"name":{"type":"string"},
            "paper":{"type":"boolean"}
        }),
        &[],
        Session::preview,
    )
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
            if let Some(seq) = anim::timeline(arena, pic) {
                let frames = anim::length(arena, pic);
                let settings = anim::setup::Settings::of(arena, pic);
                status["timeline"] = json!({"frames":frames,"fps":seq.rate.as_f64(),"tracks":seq.tracks.len(),"playback":settings.range(frames),"cel_tracks":anim::folders(seq).len(),"scene":settings.scene,"shot":settings.shot,"division":settings.division,"output_frame":anim::setup::OutputFrame::of(arena,pic).map(|r|r.rect())});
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
            if let Some(r) = self.ctx.read_response(egui::Id::unique("sue-paint-canvas")) {
                status["canvas_bounds"] =
                    json!([r.rect.left(), r.rect.top(), r.rect.right(), r.rect.bottom()]);
            }
        }
        Ok(status)
    }

    fn canvas(&mut self, a: &Json) -> Answer {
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
            }
            Some("shade") => return self.shade(a),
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
                let edit = anim::setup::create_timeline(
                    arena,
                    pic,
                    a["fps"].as_u64().unwrap_or(24) as u32,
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
        let bytes = if kind == "window" {
            self.screen()?
        } else {
            let pic = self.picture()?;
            let arena = &self.runtime.engine.world.arena;
            if kind == "layer" {
                let id = a["layer"]
                    .as_str()
                    .and_then(|s| s.parse::<EntityId>().ok())
                    .ok_or("Supply a layer UUID.")?;
                if picture::picture_of(arena, id) != Some(pic) {
                    return Err("Layer is outside the current picture.".into());
                }
                sue_io::encode_png(
                    doc::raster(arena, id).ok_or("Select a raster or exposed cel.")?,
                )?
            } else {
                let frame = a["frame"].as_u64().unwrap_or(0) as u32;
                if frame >= anim::length(arena, pic).max(1) {
                    return Err("Frame outside the picture timeline.".into());
                }
                let view = anim::frame_view(arena, pic, frame, None, Some(true));
                if let Some(side) = a["side"].as_u64() {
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
                    let options = composite::RenderOptions {
                        paper: a["paper"].as_bool().unwrap_or(true),
                        drafts: false,
                    };
                    sue_io::encode_png(
                        &composite::flatten_view(arena, pic, options, view.as_ref())
                            .ok_or("Could not render the canvas.")?,
                    )?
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
