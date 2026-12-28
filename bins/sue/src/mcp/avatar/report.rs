//! Bounded, text-first discovery of source drawings and generated motion.
use super::*;
use sue_paint::anim::editing::range;

pub(super) fn catalog() -> Json {
    let roles = Role::ALL
        .into_iter()
        .map(|r| json!({"id":r.id(),"label":r.label(),"order":r.order()}))
        .collect::<Vec<_>>();
    let controls = Channel::ALL.map(|c| json!({"id":c.id(),"label":c.label(),"axis":c.axis()}));
    let quick = Expression::ALL.map(|e| json!({"id":e.id(),"label":e.label()}));
    let defaults = Take::default();
    let formats = Format::ALL.map(|f| {
        let mut format = json!({
            "extension":f.extension(),"label":f.label(),"help":f.help(),"resizable":f.raster()
        });
        format["motion_loop"] = (f.sequence()
            || matches!(f, Format::CubismMotion | Format::Inochi | Format::Browser))
        .into();
        if f==Format::Inochi {
            format["inochi"]=json!({
                "options":["inochi_live","inochi_texture"],"inochi_live":true,
                "texture_edge":[64,8192],
                "inspect":"Use inochi.clips for the exact Session names. Live clips keep head, gaze and speech free. Texture bytes omit the thumbnail and mipmaps."
            });
        }
        if f==Format::Vrm {
            format["vrm"]=json!({"version":"0.0","view":"front_bust","options":["vrm_author","vrm_user","vrm_commercial","vrm_springs"],"users":avatar::VrmUser::ALL.map(avatar::VrmUser::id),
                "default_author":"Anonymous","commercial":false,"use":"OnlyAuthor","redistribution":false,
                "inspect":"See vrm.expressions and vrm.missing_tracking in the export result."});
        }
        if f.sequence() {
            format["default_edge"] = avatar::Item::DEFAULT_EDGE.into();
            format["max_edge"] = avatar::Item::MAX_EDGE.into();
            format["automatic_size"] =
                "Omit edge to fit the complete animation under 96 MiB.".into();
        }
        format
    });
    json!({
        "action":"list","roles":roles,"controls":controls,"quick":quick,"formats":formats,
        "take":{"fps":[1,Take::MAX_FPS],"frames":[1,Take::MAX_FRAMES],
            "default_fps":defaults.fps(),"default_frames":defaults.frames(),
            "ops":take::OPS,"ease":Ease::ALL.map(Ease::name),"max_edits":Take::MAX_FRAMES,
            "sampling":"Preview or export .png with frame, starting at 1. Fractional frames loop. Without keys, the saved pose idles. Export the loop as .item.zip."},
        "limits":{"parts":avatar::MAX_PARTS,"forms_per_part":avatar::MAX_FORMS,
            "pins_per_form":avatar::MAX_PINS,"expressions":avatar::MAX_EXPRESSIONS,"mini_states":16},
        "units":"Positions, shifts and pin radii in original picture pixels. Top left origin, x right, y down. Head angles and keyform rotation in degrees. Stop is the zero-based index in axis.",
        "workflow":"Use inspect for layer UUIDs and take keys. Try bindings, forms, a pose or take edits in preview. Send the same proposal to apply with its revision as if_revision. Omit image, edge, samples and frame on apply."
    })
}

pub(super) fn pose(pose: Pose) -> Json {
    let mut controls = json!({});
    for c in Channel::ALL {
        controls[c.id()] = pose.get(c).into();
    }
    controls
}

pub(super) fn names(rig: &Rig) -> Json {
    json!(
        rig.expressions
            .iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    )
}

fn pixels([w, h]: [u32; 2], [x, y]: [f32; 2]) -> [f32; 2] {
    [x * w as f32, y * h as f32]
}

fn form(f: &Keyform, size: [u32; 2]) -> Json {
    let pins = f
        .pins
        .iter()
        .map(|pin| {
            json!({
                "position":pixels(size,pin.position),"shift":pixels(size,pin.shift),
                "radius":pin.radius*size[0].min(size[1]) as f32
            })
        })
        .collect::<Vec<_>>();
    json!({
        "channel":f.channel.id(),"stop":f.stop,"value":f.channel.axis()[f.stop],
        "shift":pixels(size,f.shift),"scale":f.scale,"angle":f.angle,"opacity":f.opacity,"pins":pins
    })
}

fn extent(vertices: &[[f32; 2]]) -> Option<[f32; 4]> {
    let &[x, y] = vertices.first()?;
    let mut rect = [x, y, x, y];
    for &[u, v] in vertices {
        rect = [
            rect[0].min(u),
            rect[1].min(v),
            rect[2].max(u),
            rect[3].max(v),
        ];
    }
    Some(rect)
}

// A focused layer may be ignored, invisible or masked. Report its own
// exact raster separately from the padded texture captured by the player.
fn original(arena: &Arena, id: EntityId) -> Option<Json> {
    let tile = doc::raster(arena, id)?;
    let [w, h] = [tile.width(), tile.height()];
    if tile.format() != sue_core::PixelFormat::Rgba8
        || w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 16 * 1024 * 1024
    {
        return None;
    }
    let mut bounds = [w, h, 0, 0];
    for (y, row) in tile.bytes()?.chunks_exact(w as usize * 4).enumerate() {
        let pixels = row.as_chunks::<4>().0;
        if let Some(l) = pixels.iter().position(|p| p[3] != 0) {
            let r = pixels.iter().rposition(|p| p[3] != 0)?;
            bounds[0] = bounds[0].min(l as u32);
            bounds[1] = bounds[1].min(y as u32);
            bounds[2] = bounds[2].max(r as u32 + 1);
            bounds[3] = y as u32 + 1;
        }
    }
    Some(json!({"size":[w,h],"alpha_bounds":(bounds[2]!=0).then_some(bounds)}))
}

fn layer(arena: &Arena, model: &Draft, part: &Setup, studio: Option<&Studio>) -> Answer {
    let id = part.layer;
    model.path(arena, id)?;
    let source = arena.get_by_id(id).map_err(err)?;
    let name = source.name().chars().take(160).collect::<String>();
    let visible = std::iter::once(id)
        .chain(doc::folders_around(arena, id))
        .all(|layer| {
            arena
                .get_by_id(layer)
                .is_ok_and(|e| picture::LayerStyle::of(e).visible)
        });
    let mut item = json!({
        "id":id.to_string(),"name":name,"name_truncated":name.len()!=source.name().len(),
        "folder":doc::folder_of(arena,id).map(|f|f.to_string()),
        "source_visible":visible,"source_locked":!range::layer_editable(arena,id),
        "role":part.role.id(),"strength":part.strength,"clip":part.clip.map(|base|base.to_string()),
        "grid":part.grid,"pivot":part.pivot.map(|p|pixels(model.size,p)),
        "form_count":part.forms.len()
    });
    if let Some(studio) = studio
        && part.role != Role::Ignore
    {
        item["empty"] = studio.empty().contains(&id).into();
        if let Some((i, info)) = studio
            .parts()
            .iter()
            .enumerate()
            .find(|(_, p)| p.layer == id)
        {
            item["index"] = i.into();
            item["bounds"] = json!(info.bounds);
            item["effective_pivot"] = json!(info.pivot);
            item["normal_only"] = info.normal_only.into();
            if let Some(mesh) = studio.mesh(i) {
                let controls = mesh
                    .bindings
                    .iter()
                    .filter_map(|b| Channel::ALL.get(b.parameter).map(|c| c.id()))
                    .collect::<Vec<_>>();
                item["controls"] = json!(controls);
                item["vertex_count"] = mesh.vertices.len().into();
                item["opacity"] = mesh.opacity.into();
            }
            if let Some((vertices, alpha)) = studio.posed(i, model.rig.pose) {
                item["posed_bounds"] = json!(extent(&vertices));
                item["posed_opacity"] = alpha.into();
            }
        }
    }
    Ok(item)
}

fn page(
    offset: &Json,
    count: usize,
    limit: usize,
    reply: &mut Json,
) -> Result<std::ops::Range<usize>, String> {
    let start = usize::try_from(offset.as_u64().unwrap_or(0))
        .ok()
        .filter(|&n| n <= count)
        .ok_or("Use the next_offset returned for this list.")?;
    let end = start.saturating_add(limit).min(count);
    reply["offset"] = start.into();
    reply["next_offset"] = json!((end < count).then_some(end));
    Ok(start..end)
}

fn performance(take: &Take, offset: &Json) -> Answer {
    let keys = take.keys();
    let mut result = json!({"fps":take.fps(),"frames":take.frames(),"key_count":keys.len()});
    let rows = page(offset, keys.len(), 8, &mut result)?;
    result["keys"] = Json::Array(
        keys[rows]
            .iter()
            .map(|&(frame, p, ease)| json!({"frame":frame,"pose":pose(p),"ease":ease.name()}))
            .collect(),
    );
    Ok(result)
}

pub(super) fn describe(
    arena: &Arena,
    model: &Draft,
    studio: Option<&Studio>,
    focus: Option<EntityId>,
    a: &Json,
) -> Answer {
    let rig = &model.rig;
    let head = rig.head.map(|[l, t, r, b]| {
        let [l, t] = pixels(model.size, [l, t]);
        let [r, b] = pixels(model.size, [r, b]);
        [l, t, r, b]
    });
    let mut reply = json!({
        "action":a["action"],"picture":model.page.to_string(),"canvas":model.size,
        "saved":model.saved,"picture_locked":picture::is_locked(arena.get_by_id(model.page).map_err(err)?),
        "base":if model.fresh {"suggested"} else {"saved"},
        "sort":rig.sort,"head":head,"pose":pose(rig.pose),"expressions":names(rig),
        "layer_count":rig.parts.len(),"bound_count":rig.parts.iter().filter(|p|p.role!=Role::Ignore).count(),
        "coordinates":"Top-left picture pixels, x right, y down. Rectangles [left,top,right,bottom] exclude the far edge. Bounds include texture padding. Posed bounds cover mesh vertices before clipping. Index is player draw order from the back."
    });
    if a["action"] == "inspect" || a.get("take").is_some() || a.get("key_offset").is_some() {
        reply["take"] = performance(&rig.take, &a["key_offset"])?;
    }
    if let Some(frame) = a.get("frame") {
        reply["frame"] = frame.clone();
    }
    if let Some(studio) = studio {
        reply["effective_head"] = json!(studio.head());
        let matches: Vec<_> = studio
            .eye_clips(rig)
            .into_iter()
            .map(|(layer, eye)| json!({"layer":layer.to_string(),"clip":eye.to_string()}))
            .collect();
        if !matches.is_empty() {
            reply["suggested_eye_clips"] = Json::Array(matches);
        }
        reply["mesh_count"] = studio.parts().len().into();
        reply["empty_count"] = studio.empty().len().into();
        reply["normal_only_count"] = studio
            .parts()
            .iter()
            .filter(|p| p.normal_only)
            .count()
            .into();
    }
    if let Some(id) = focus {
        let part = rig.part(id).ok_or("Choose a layer from this picture.")?;
        reply["layer"] = id.to_string().into();
        reply["part"] = layer(arena, model, part, studio)?;
        if let Some(source) = original(arena, id) {
            reply["raw_raster"] = source;
        }
        let take = page(&a["offset"], part.forms.len(), 8, &mut reply)?;
        reply["forms"] = Json::Array(
            part.forms[take]
                .iter()
                .map(|f| form(f, model.size))
                .collect(),
        );
    } else {
        let take = page(&a["offset"], rig.parts.len(), 24, &mut reply)?;
        let rows = rig.parts[take]
            .iter()
            .map(|p| layer(arena, model, p, studio))
            .collect::<Result<Vec<_>, _>>()?;
        reply["layers"] = Json::Array(rows);
    }
    Ok(reply)
}
