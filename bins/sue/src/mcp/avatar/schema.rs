//! Keep axis names and numeric ranges in sync with the native avatar model.
use super::*;

pub(super) fn spec() -> Tool {
    let id = json!({"type":"string","format":"uuid"});
    let point = json!({"type":"array","minItems":2,"maxItems":2,"items":{"type":"number"}});
    let expression = json!({"type":"string","minLength":1,"maxLength":80});
    let mut channels = json!({});
    for c in Channel::ALL {
        channels[c.id()] = json!({
            "type":"number","minimum":c.axis().first(),"maximum":c.axis().last()
        });
    }
    let quick = json!({"type":"string","enum":Expression::ALL.map(Expression::id),
        "description":"Start from a built-in expression. Use either quick or recall."});
    let pose = json!({"type":"object","additionalProperties":false,"minProperties":1,"properties":channels,
        "description":"Adjust these controls after quick or recall. Angles are in degrees. Use list for ranges."});
    let frame = json!({"type":"integer","minimum":1,"maximum":Take::MAX_FRAMES});
    let key = json!({
        "type":"object","additionalProperties":false,"required":["op","frame"],
        "properties":{
            "op":{"type":"string","enum":take::OPS},"frame":frame,"to":frame,
            "ease":{"type":"string","enum":Ease::ALL.map(Ease::name),"description":"From this key to the next. Inserts default to smooth."},
            "quick":quick,"recall":expression,"pose":pose
        },
        "description":"Insert at an empty frame using the draft pose. Replace edits an existing key and retains unspecified values. Either may start from quick or recall. Shift requires only frame and to. Delete takes only frame."
    });
    let take = json!({
        "type":"object","additionalProperties":false,"minProperties":1,
        "properties":{
            "fps":{"type":"integer","minimum":1,"maximum":Take::MAX_FPS},"frames":frame,
            "keys":{"type":"array","minItems":1,"maxItems":Take::MAX_FRAMES,"items":key}
        },
        "description":"Preview or apply one ordered batch of performance edits. Frames start at 1. Move or delete trailing keys before shortening the loop."
    });
    let binding = json!({
        "type":"object","additionalProperties":false,"required":["layer"],
        "properties":{
            "layer":id,
            "role":{"type":"string","enum":Role::ALL.map(Role::id).as_slice()},
            "strength":{"type":"number","minimum":0,"maximum":2},
            "pivot":{"anyOf":[point,{"type":"null"}],"description":"Canvas point or null for automatic."},
            "grid":{"type":"integer","minimum":0,"maximum":24,"description":"Subdivisions on the long side. 0 for automatic or 2 through 24."},
            "clip":{"anyOf":[id,{"type":"null"}],"description":"Earlier unclipped base layer UUID, or null to unclip."},
            "replace":{"type":"boolean","description":"Confirm discarding custom settings or forms when changing a saved layer to ignore."}
        }
    });
    let pin = json!({
        "type":"object","additionalProperties":false,"required":["position","shift","radius"],
        "properties":{"position":point,"shift":point,
            "radius":{"type":"number","exclusiveMinimum":0,"description":"Pixel falloff distance, 0.001 to 3 times the shorter canvas side."}}
    });
    let form = json!({
        "type":"object","additionalProperties":false,"required":["layer","channel","stop"],
        "properties":{
            "layer":id,"channel":{"type":"string","enum":Channel::ALL.map(Channel::id)},
            "stop":{"type":"integer","minimum":0,"description":"Zero-based index into this channel's axis. For head_yaw, index 4 is +30 degrees."},
            "shift":point,"scale":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"number","minimum":0.01,"maximum":5}},
            "angle":{"type":"number","minimum":-180,"maximum":180,"description":"Clockwise degrees around the pivot."},
            "opacity":{"anyOf":[{"type":"number","minimum":0,"maximum":1},{"type":"null"}],"description":"Stop opacity factor, or null for generated."},
            "pins":{"type":"array","maxItems":avatar::MAX_PINS,"items":pin,"description":"Replace the pin list for this stop. Use [] to clear."},
            "replace":{"type":"boolean","description":"Required true to edit an existing custom form. Omitted fields stay unchanged."},
            "remove":{"type":"boolean","description":"Remove the custom form at this stop. Supply only layer, channel, stop and remove."}
        }
    });
    tool(
        "sue_avatar",
        concat!(
            "Rig layered raster art for 2D VTubing. List roles, controls, quick expressions and player formats. ",
            "Inspect a saved rig or automatic suggestions. Suggest gives fresh bindings without saving. ",
            "Template creates a fresh drawing with separate layers for anime art. ",
            "Preview a proposal or a take frame. Resend edits as apply with if_revision for one undo step. ",
            "Points and shifts use original picture pixels from top left, right and down. Left and right mean canvas sides. ",
            "Export to a new workspace file. No camera, timeline or source pixels are edited."
        ),
        json!({
            "action":{"enum":["list","template","inspect","suggest","preview","apply","export"]},
            "width":{"type":"integer","minimum":128,"maximum":4096,"description":"Template width, defaults to 1200 px."},
            "height":{"type":"integer","minimum":128,"maximum":4096,"description":"Template height, defaults to 1350 px."},
            "picture":{"type":"string","format":"uuid","description":"Optional guard for the currently active picture."},
            "layer":{"type":"string","format":"uuid","description":"Focus the report on this raster UUID and include its custom forms."},
            "offset":{"type":"integer","minimum":0,"description":"Continue layers, or forms if layer is set, using next_offset."},
            "reset":{"type":"boolean","description":"Explicitly redo the saved rig's suggestions, discarding manual assignments, head, pivots and forms. Keeps pose, named expressions and take."},
            "bindings":{"type":"array","minItems":1,"maxItems":avatar::MAX_PARTS,"items":binding,
                "description":"Change selected assignments together, leaving other parts intact. Use role ignore to exclude a part."},
            "sort":{"type":"boolean","description":"Sort by role. False keeps source order."},
            "head":{"anyOf":[{"type":"array","minItems":4,"maxItems":4,"items":{"type":"number"}},{"type":"null"}],
                "description":"Head rectangle [left,top,right,bottom] in pixels, or null for automatic."},
            "forms":{"type":"array","minItems":1,"maxItems":avatar::MAX_FORMS,"items":form,
                "description":"Shape adjustments at parameter stops, independent of animation frames."},
            "take":take,
            "key_offset":{"type":"integer","minimum":0,"description":"Continue take.keys using take.next_offset, independent of layers and forms."},
            "frame":{"type":"number","minimum":1,"description":"Sample the looping take in preview or .png export. Fractional frames allowed. Without keys the pose idles. Omit top-level pose, quick, recall and perform."},
            "quick":quick,
            "recall":{"type":"string","description":"Start the pose from an exact saved expression name instead of quick."},
            "pose":pose,
            "perform":{"type":"object","additionalProperties":false,"required":["seconds"],"properties":{
                "seconds":{"type":"number","minimum":0,"maximum":86400},
                "follow":point,"talk":{"type":"number","minimum":0,"maximum":1}
            },"description":"Sample performance last. Optional follow is an on-canvas target, talk is mouth opening. Apply stores the sampled pose."},
            "save_expression":expression,
            "replace_expression":{"type":"boolean","description":"Required true to overwrite an existing expression with save_expression."},
            "remove_expression":expression,
            "image":{"type":"boolean","description":"Preview only. Return transparent PNG, default 768 px maximum edge. Omit image and edge for numbers only."},
            "edge":{"type":"integer","minimum":1,"maximum":8192,"description":"Maximum side. Preview requests an image, up to 1024. Raster exports never upscale."},
            "samples":{"type":"array","minItems":1,"maxItems":MAX_SAMPLES,
                "items":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0}},
                "description":"Preview only. Sample original picture pixels [x,y] on transparency. Returns straight RGBA at full resolution."},
            "name":{"type":"string","description":"Optional template title or required export filename. Choose .item.zip for a loop, .motion.veado for an animated PNGtuber, .cubism.zip for motion and expression files, .zip for four states, .png, .inp, .html, .vrm for a tracked portrait, .psd, .veado, .save or .pngRemix."},
            "vrm_user":{"type":"string","enum":avatar::VrmUser::ALL.map(avatar::VrmUser::id),"description":"Only for .vrm. Who can perform with this character. Defaults to OnlyAuthor."},
            "inochi_live":{"type":"boolean","description":"Only for .inp. Add live facial expressions alongside saved poses. Default true."},
            "inochi_texture":{"type":"integer","minimum":64,"maximum":8192,"description":"Only for .inp. Cap each individual texture without resizing the rig. Omit for full detail."},
            "vrm_springs":{"type":"boolean","description":"Only for .vrm. Include spring motion on hair, earrings and ribbons. Default true."},
            "vrm_author":{"type":"string","maxLength":80,"description":"Only for .vrm. Public artist credit on one line. Blank uses Anonymous."},
            "vrm_commercial":{"type":"boolean","description":"Only for .vrm. Permit commercial use by permitted performers. Default false. Redistribution stays prohibited."},
            "include_expressions":{"type":"boolean","description":"For .veado only. Include up to 15 saved expressions after the current state. HTML always includes saved expressions."}
        }),
        &["action"],
        dispatch,
    )
}
