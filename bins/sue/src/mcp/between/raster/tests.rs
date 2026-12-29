//! Exercise the registered MCP path, including Session's revision and batch
//! checks. Colors distinguish geometry from the chosen key's silhouette.
use super::super::super::{Session, files::Private};
use super::*;
use sue_core::{PixelFormat, RasterTile2D};

const TOOL: &str = "sue_raster_between";
#[test]
fn the_pivot_returns_reusable_bends_and_preserves_custom_work() {
    let mut raw = json!([{"turn_about":0,"guides":[
        {"from":[8,8],"to":[10,10],"offset":[1,-2]},
        {"from":[16,8],"to":[10,18]}
    ]}]);
    let r = regions::decode(&raw, [32, 32]).unwrap();
    assert_eq!(r[0].guides[0].offset, [1., -2.]);
    assert!(r[0].guides[1].offset[0] > 2.);
    assert_eq!(regions::decode(&regions::encode(&r), [32, 32]).unwrap(), r);
    raw[0]["turn_about"] = json!(1);
    assert!(regions::decode(&raw, [32, 32]).is_err());
    raw[0]["turn_about"] = json!(2);
    assert!(regions::decode(&raw, [32, 32]).is_err());
}

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn scene(s: &mut Session, marker: bool) -> (EntityId, [EntityId; 2]) {
    s.execute(
        "sue_canvas",
        &json!({"action":"new","width":96,"height":64,"transparent":true}),
    )
    .unwrap();
    let page = s.picture().unwrap();
    s.context(|cx| {
        let timeline = anim::new_timeline(cx.arena(), page, 13, 16);
        cx.apply(ArenaEdit(timeline)).unwrap();
        let mut seq = anim::timeline(cx.arena(), page).unwrap().clone();
        let folder = anim::track_folder(&seq.tracks[0]).unwrap();
        let keys = [(2, 16, RED), (10, 48, BLUE)].map(|(frame, x, color)| {
            let mut bytes = vec![0; 96 * 64 * 4];
            let mut dab = |x: usize, y: usize, rgba: [u8; 4]| {
                for row in y - 4..y + 4 {
                    for col in x - 4..x + 4 {
                        let i = (row * 96 + col) * 4;
                        bytes[i..i + 4].copy_from_slice(&rgba);
                    }
                }
            };
            dab(x, 32, color);
            if marker {
                dab(72, 48, GREEN);
            }
            let tile = RasterTile2D::from_bytes(96, 64, PixelFormat::Rgba8, bytes).unwrap();
            let (spawn, cel) =
                doc::add_layer_pixels(cx.arena(), page, Some(folder), format!("Key {frame}"), tile)
                    .unwrap();
            cx.apply(ArenaEdit(spawn)).unwrap();
            seq = anim::assign(&seq, 0, frame, Some(cel), page, 16);
            cel
        });
        cx.apply(ArenaEdit(anim::set(page, seq, "Expose keys")))
            .unwrap();
        (folder, keys)
    })
}

fn pixel(s: &Session, cel: EntityId, x: usize, y: usize) -> [u8; 4] {
    let tile = doc::raster(&s.runtime.engine.world.arena, cel).unwrap();
    let i = (y * 96 + x) * 4;
    tile.bytes().unwrap()[i..i + 4].try_into().unwrap()
}

fn rejected(s: &mut Session, args: &Json) -> String {
    let before = s.runtime.revision();
    let depth = s.runtime.engine.history.depth();
    let message = s.execute(TOOL, args).unwrap_err();
    assert_eq!(s.runtime.revision(), before, "{args}");
    assert_eq!(s.runtime.engine.history.depth(), depth, "{args}");
    message
}

fn history(s: &mut Session, kind: &str) {
    let result = s.execute("sue_action", &json!({"kind":kind})).unwrap();
    assert_eq!(result["history_moved"], true);
}

#[test]
fn a_bent_hold_previews_and_applies_the_same_pixels_in_one_edit() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, [a, b]) = scene(&mut s, false);
    let layer = folder.to_string();
    let page = s.picture().unwrap();
    let depth = s.runtime.engine.history.depth();
    let before = anim::timeline(&s.runtime.engine.world.arena, page)
        .unwrap()
        .clone();
    let plan = s
        .execute(TOOL, &json!({"action":"plan","layer":layer,"frame":5}))
        .unwrap();
    assert_eq!(plan["changed"], false);
    assert_eq!(plan["first"], a.to_string());
    assert_eq!(plan["last"], b.to_string());
    assert_eq!(plan["moving_layers"], json!([a.to_string(), b.to_string()]));
    assert_eq!(plan["canvas_size"], json!([96, 64]));
    assert_eq!(
        plan["key_bounds"],
        json!([[12, 28, 20, 36], [44, 28, 52, 36]])
    );
    assert_eq!(plan["start_frame"], 2);
    assert_eq!(plan["end_frame"], 10);
    assert_eq!(plan["frames"], json!([3, 4, 5, 6, 7, 8, 9]));
    let mut regions = plan["regions"].clone();
    assert_eq!(regions[0]["guides"][0]["from"], json!([16., 32.]));
    assert_eq!(regions[0]["guides"][0]["to"], json!([48., 32.]));
    regions[0]["guides"][0]["offset"] = json!([0, -8]);
    let request = json!({
        "action":"preview","layer":layer,"frame":5,"preview_frame":7,
        "frames":[4,6,9],"timing":"smooth","size":[96,64],
        "regions":regions,"if_revision":plan["revision"]
    });
    let proof = s.execute(TOOL, &request).unwrap();
    assert_eq!(proof["changed"], false);
    assert_eq!(proof["revision"], plan["revision"]);
    assert_eq!(proof["held_frame"], 6);
    assert_eq!(proof["weight"], 0.5);
    assert_eq!(
        proof["region_samples"][0],
        json!({"source":"last","points":[[32.,24.]]})
    );
    assert_eq!(proof["proof_pixels"]["bounds"], json!([28, 20, 36, 28]));
    assert_eq!(proof["proof_pixels"]["visible"], 64);
    assert_eq!(proof["proof_pixels"]["mean_rgb"], json!([0, 0, 255]));
    assert_eq!(proof["size"], json!([96, 64]));
    assert!(
        proof["image_block"]["data"]
            .as_str()
            .unwrap()
            .starts_with("iVBOR")
    );
    assert!(
        s.execute(
            "sue_batch",
            &json!({"steps":[{"tool":TOOL,"arguments":request}]})
        )
        .is_err()
    );
    assert_eq!(s.runtime.engine.history.depth(), depth);

    let apply = json!({
        "action":"apply","layer":layer,"frame":5,"if_revision":proof["revision"],
        "frames":proof["frames"],"timing":proof["timing"],"regions":proof["regions"]
    });
    let result = s.execute(TOOL, &apply).unwrap();
    assert_eq!(result["changed"], true);
    assert_eq!(s.runtime.engine.history.depth(), depth + 1);
    assert_eq!(result["inserted"].as_array().unwrap().len(), 3);
    let arena = &s.runtime.engine.world.arena;
    let after = anim::timeline(arena, page).unwrap().clone();
    let row = &after.tracks[0];
    assert_eq!(row.clips().len(), 5);
    assert_eq!(anim::cel_at(row, after.rate, 3), Some(a));
    assert_eq!(anim::cel_at(row, after.rate, 10), Some(b));
    for (i, frame) in [4, 6, 9].into_iter().enumerate() {
        let cel = anim::cel_at(row, after.rate, frame).unwrap();
        assert_eq!(
            result["inserted"][i],
            json!({"frame":frame,"cel":cel.to_string()})
        );
        assert_eq!(doc::folder_of(arena, cel), Some(folder));
    }
    let cel = anim::cel_at(row, after.rate, 7).unwrap();
    assert_eq!(pixel(&s, cel, 32, 24), BLUE);
    assert_eq!(pixel(&s, cel, 32, 32), [0; 4]);
    assert_eq!(pixel(&s, a, 16, 32), RED);
    assert_eq!(pixel(&s, b, 48, 32), BLUE);
    assert!(rejected(&mut s, &apply).contains("Stale revision"));
    history(&mut s, "undo");
    assert_eq!(
        anim::timeline(&s.runtime.engine.world.arena, page),
        Some(&before)
    );
    assert!(s.runtime.engine.world.arena.handle_of(cel).is_none());
    history(&mut s, "redo");
    assert_eq!(
        anim::timeline(&s.runtime.engine.world.arena, page),
        Some(&after)
    );
    assert_eq!(pixel(&s, cel, 32, 24), BLUE);
}

#[test]
fn numeric_proofs_follow_eased_holds_and_always_show_the_exact_keys() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene(&mut s, false);
    for (frame, held, weight, switch, source, x, rgb) in [
        (3, 2, 0., 0., "first", 16., RED),
        (5, 4, 0.0625, 0.25, "first", 18., RED),
        (7, 6, 0.25, 0.25, "last", 24., BLUE),
        (10, 10, 1., 1., "last", 48., BLUE),
    ] {
        let proof = s
            .execute(
                TOOL,
                &json!({
                    "action":"preview","layer":folder.to_string(),"frame":2,
                    "frames":[4,6],"timing":"ease_in","preview_frame":frame,
                    "regions":[{"guides":[{"from":[16,32],"to":[48,32]}],"switch_at":switch}]
                }),
            )
            .unwrap();
        assert_eq!(proof["changed"], false);
        assert_eq!(proof["held_frame"], held);
        assert_eq!(proof["weight"], weight);
        assert_eq!(
            proof["region_samples"][0],
            json!({"source":source,"points":[[x,32.]]})
        );
        assert_eq!(proof["proof_pixels"]["mean_rgb"], json!(rgb[..3]));
        assert!(proof.get("image_block").is_none());
    }
}

#[test]
fn paired_polygons_keep_unselected_ink_and_allow_a_stationary_back_region() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, _) = scene(&mut s, true);
    let layer = folder.to_string();
    let front = json!({
        "first_mask":[[8,24],[24,24],[24,40],[8,40]],
        "last_mask":[[40,24],[56,24],[56,40],[40,40]],
        "guides":[{"from":[14,32],"to":[46,32]},{"from":[18,32],"to":[50,32]}],
        "switch_at":0.75
    });
    let mut args =
        json!({"action":"preview","layer":layer,"frame":2,"frames":[6],"regions":[front]});
    let held = s.execute(TOOL, &args).unwrap();
    assert_eq!(held["proof_pixels"]["bounds"], json!([28, 28, 76, 52]));
    assert_eq!(
        held["region_samples"][0]["points"],
        json!([[30., 32.], [34., 32.]])
    );
    // Separate the two guides at half motion. Only the selected
    // square should grow, even though the guide endpoints still match.
    args["regions"][0]["guides"][0]["offset"] = json!([-2, 0]);
    args["regions"][0]["guides"][1]["offset"] = json!([2, 0]);
    let enlarged = s.execute(TOOL, &args).unwrap();
    assert_eq!(
        enlarged["region_samples"][0]["points"],
        json!([[28., 32.], [36., 32.]])
    );
    assert!(
        enlarged["proof_pixels"]["visible"].as_u64().unwrap()
            > held["proof_pixels"]["visible"].as_u64().unwrap()
    );
    // Bend the moving square exactly onto the stationary marker.
    // Reversing only the depth order must change which one is visible.
    let marker = json!({
        "first_mask":[[64,40],[80,40],[80,56],[64,56]],
        "last_mask":[[64,40],[80,40],[80,56],[64,56]],"guides":[]
    });
    let mut overlap = front.clone();
    overlap["guides"] = json!([{"from":[16,32],"to":[48,32],"offset":[40,16]}]);
    for (regions, rgb) in [
        (json!([marker, overlap]), RED),
        (json!([overlap, marker]), GREEN),
    ] {
        args["regions"] = regions;
        let occluded = s.execute(TOOL, &args).unwrap();
        assert_eq!(occluded["proof_pixels"]["mean_rgb"], json!(rgb[..3]));
    }
    args["regions"] = json!([{"guides":[]},front]);
    let review = s.execute(TOOL, &args).unwrap();
    assert_eq!(review["region_samples"][1]["source"], "first");
    assert_eq!(review["proof_pixels"], held["proof_pixels"]);
    let apply = json!({"action":"apply","layer":layer,"frame":2,"frames":[6],
        "regions":review["regions"],"if_revision":review["revision"]});
    s.execute(TOOL, &apply).unwrap();
    let seq = anim::timeline(&s.runtime.engine.world.arena, s.picture().unwrap()).unwrap();
    let cel = anim::cel_at(&seq.tracks[0], seq.rate, 6).unwrap();
    assert_eq!(pixel(&s, cel, 16, 32), [0; 4]);
    assert_eq!(pixel(&s, cel, 32, 32), RED);
    assert_eq!(pixel(&s, cel, 72, 48), GREEN);
}

#[test]
fn proof_statistics_ignore_transparent_colors_and_weight_soft_pixels() {
    let mut image = between::Bitmap {
        size: [3, 1],
        rgba: vec![255, 0, 0, 128, 0, 255, 0, 0, 0, 0, 255, 64],
        bounds: [0., 0., 3., 1.],
    };
    assert_eq!(
        pixels(&image),
        json!({"size":[3,1],"bounds":[0,0,3,1],"visible":2,"mean_rgb":[170,0,85]})
    );
    image.rgba.fill(0);
    assert_eq!(
        pixels(&image),
        json!({"size":[3,1],"bounds":null,"visible":0,"mean_rgb":null})
    );
}

#[test]
fn malformed_or_unreviewed_edits_and_locked_keys_never_change_the_picture() {
    let root = Private::new().unwrap();
    let mut s = Session::boot(&root.0, true).unwrap();
    let (folder, [first, last]) = scene(&mut s, false);
    let layer = folder.to_string();
    let revision = s.runtime.revision();
    let mut apply = json!({"action":"apply","layer":layer,"frame":2,"frames":[6]});
    assert!(rejected(&mut s, &apply).contains("if_revision"));
    apply["if_revision"] = revision.into();
    let guide = json!({"from":[16,32],"to":[48,32]});
    let region = json!({"guides":[guide]});
    let polygon = json!([[8, 24], [24, 24], [24, 40], [8, 40]]);
    for invalid in [
        json!([]),
        json!([{"guides":[]}]),
        json!([{"guides":[guide],"extra":0}]),
        json!([{"guides":[guide],"switch_at":1.000000001}]),
        json!([{"guides":[guide],"first_mask":polygon}]),
        json!([{"guides":[guide],"first_mask":polygon,"last_mask":polygon}]),
        json!([{"guides":[guide],"first_mask":[[8,24],[24,40],[8,40],[24,24]],"last_mask":[[40,24],[56,24],[56,40],[40,40]]}]),
        json!([{"guides":[guide],"first_mask":[[8,24],[24,24]],"last_mask":polygon}]),
        json!([{"guides":[{"from":[16,32],"to":[48,32],"bend":[0,4]}]}]),
        json!([{"guides":[{"from":[16,32],"to":[48,32],"offset":[0,1,2]}]}]),
        json!([{"guides":[{"from":[16,32],"to":[48,32],"offset":[0,1e20]}]}]),
        json!([{"guides":[{"from":[16,32],"to":[96.000000001,32]}]}]),
        json!([region, region]),
        json!([{"guides":vec![guide.clone();model::MAX_GUIDES+1]}]),
        json!(vec![region.clone(); model::MAX_REGIONS + 1]),
        json!([{"guides":[guide],"first_mask":vec![[1,1];model::MAX_VERTICES+1],"last_mask":polygon}]),
    ] {
        let mut bad = apply.clone();
        bad["regions"] = invalid;
        rejected(&mut s, &bad);
        // Even a key proof must not launder a bad region into a replayable plan.
        bad["action"] = "preview".into();
        bad["preview_frame"] = 2.into();
        rejected(&mut s, &bad);
    }
    let mut no_frames = apply.clone();
    no_frames.as_object_mut().unwrap().remove("frames");
    rejected(&mut s, &no_frames);
    for bad in [
        json!({"frames":[]}),
        json!({"frames":[2]}),
        json!({"frames":[10]}),
        json!({"frames":[6,6]}),
        json!({"frames":[6,4]}),
        json!({"frames":[4.5]}),
        json!({"timing":"fast"}),
        json!({"preview_frame":5}),
        json!({"size":[64,64]}),
        json!({"action":"preview","size":[1,2049]}),
        json!({"action":"preview","preview_frame":11}),
        json!({"layer":first.to_string()}),
        json!({"action":"plan","size":[64,64]}),
    ] {
        let mut request = apply.clone();
        request
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        rejected(&mut s, &request);
    }
    for id in [first, last, folder, s.picture().unwrap()] {
        s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::LOCKED, true))))
            .unwrap();
        apply["if_revision"] = s.runtime.revision().into();
        rejected(&mut s, &apply);
        history(&mut s, "undo");
    }
    assert!(rejected(&mut s, &apply).contains("Stale revision"));
}
