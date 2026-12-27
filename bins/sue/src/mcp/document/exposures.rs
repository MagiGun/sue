//! Read and adjust the same cel assignments edited by dragging a timeline
//! boundary. A requested frame is exact. Never silently clamp onto a key.
use super::*;
use anim::cels::drawing::Role;
use anim::editing::{key_moves, move_key, range};
use sue_core::EntityId;

const PAGE: usize = 80;

fn check_keys(a: &Json, allowed: &[&str]) -> Result<(), String> {
    if a.as_object()
        .is_none_or(|obj| obj.keys().any(|k| !allowed.contains(&k.as_str())))
    {
        return Err(format!("Expected only {}.", allowed.join(", ")));
    }
    Ok(())
}

impl Session {
    pub(super) fn seek(&mut self, args: &Json) -> Answer {
        check_keys(args, &["action", "frame"])?;
        let pic = self.active_picture()?;
        let arena = &self.runtime.engine.world.arena;
        let applet = self
            .runtime
            .applets
            .get_mut(&self.paint)
            .ok_or("Open the Paint workspace.")?;
        let cursor = applet
            .playhead(arena)
            .ok_or("Select a picture with a timeline.")?;
        if !cursor.enabled {
            return Err("Enable the timeline before seeking with anim.timeline.enable.".into());
        }
        let frame = args["frame"]
            .as_u64()
            .and_then(|f| u32::try_from(f).ok())
            .filter(|&f| f < anim::length(arena, pic))
            .ok_or("Choose a zero-based frame inside this timeline.")?;
        if !applet.set_playhead(arena, frame) {
            return Err("Finish the active edit before seeking.".into());
        }
        self.frames(3);
        self.state(&json!({}))
    }

    pub(super) fn exposures(&mut self, a: &Json) -> Answer {
        let moving = a["action"] == "move_exposure";
        if moving {
            check_keys(a, &["action", "layer", "frame", "to_frame"])?;
        } else {
            check_keys(a, &["action", "layer", "offset"])?;
        }
        let picture = self.picture()?;
        let arena = &self.runtime.engine.world.arena;
        let seq = anim::timeline(arena, picture).ok_or("Select a picture with a timeline.")?;
        let length = anim::length(arena, picture);
        let offset = a.get("offset").map_or(Ok(0), |n| {
            n.as_u64()
                .and_then(|i| usize::try_from(i).ok())
                .ok_or("Expected a nonnegative offset.")
        })?;
        if !moving && a.get("layer").is_none() {
            let rows = anim::folders(seq);
            let mut folders = Vec::new();
            for &index in rows.iter().skip(offset).take(PAGE) {
                let row = &seq.tracks[index];
                folders.push(json!({
                    "layer":anim::track_folder(row).map(|v|v.to_string()),
                    "name":anim::track_name(arena,row),
                    "editable":range::editable(arena,row),
                    "count":row.clips().len()
                }));
            }
            return Ok(
                json!({"folders":folders,"count":rows.len(),"next_offset":more(offset,rows.len()),"frames":length}),
            );
        }
        let folder = a["layer"]
            .as_str()
            .and_then(|s| s.parse::<EntityId>().ok())
            .ok_or("Supply an animation folder UUID as layer.")?;
        let index = anim::track_of(seq, folder)
            .filter(|_| picture::picture_of(arena, folder) == Some(picture))
            .ok_or("Select an animation folder on the current timeline.")?;
        let row = &seq.tracks[index];
        let editable = range::editable(arena, row);
        if moving {
            if !editable {
                return Err("The animation folder or a parent is locked.".into());
            }
            let position = |key: &str| {
                a[key]
                    .as_u64()
                    .filter(|n| *n < u64::from(length))
                    .map(|v| v as u32)
                    .ok_or_else(|| format!("Choose a zero-based {key} inside this timeline."))
            };
            let from = position("frame")?;
            let to = position("to_frame")?;
            let limits = key_moves(seq, index, from, length)
                .ok_or("Choose the start of an exposure, including a blank one.")?;
            if !limits.contains(&to) || to == from {
                return Err(format!(
                    "Choose a different frame in {}..={} without crossing another exposure.",
                    limits.start(),
                    limits.end()
                ));
            }
            let moved =
                move_key(seq, index, from, to, length).ok_or("Cannot move that assignment.")?;
            let name = sue_lang::tr!("paint", "move-cels");
            let edit = anim::set(picture, moved, &name);
            self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
            self.frames(3);
            return Ok(json!({"layer":folder.to_string(),"from":from,"frame":to}));
        }
        let keys = anim::keys(row, seq.rate);
        let mut items = Vec::new();
        for (i, &(frame, cel)) in keys.iter().enumerate().skip(offset).take(PAGE) {
            let next = keys.get(i + 1).map_or(length, |v| v.0.min(length));
            let drawing = cel.and_then(|id| arena.get_by_id(id).ok());
            let low = if i == 0 {
                0
            } else {
                keys[i - 1].0.saturating_add(1)
            };
            let last = next.saturating_sub(1);
            items.push(json!({
                "frame":frame,"last_frame":last,
                "move_range":(editable && low<=frame && frame<=last && next>frame).then_some([low,last]),
                "cel":cel.map(|v|v.to_string()),"name":drawing.map(|e|e.name()),
                "role":drawing.and_then(Role::of).map(Role::name)
            }));
        }
        Ok(
            json!({"layer":folder.to_string(),"name":anim::track_name(arena,row),"editable":editable,"count":keys.len(),"exposures":items,"next_offset":more(offset,keys.len())}),
        )
    }
}

fn more(offset: usize, total: usize) -> Option<usize> {
    let next = offset.saturating_add(PAGE);
    (next < total).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeking_follows_the_editor_without_creating_history_or_wrapping() {
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        let run = |s: &mut Session, a: Json| s.execute("sue_canvas", &a).unwrap();
        let seek = |frame: u64| json!({"action":"seek","frame":frame});
        run(&mut s, json!({"action":"new","width":64,"height":32}));
        assert!(s.execute("sue_canvas", &seek(0)).is_err());
        run(&mut s, json!({"action":"timeline","frames":240}));
        let before = s.state(&json!({})).unwrap();
        assert_eq!(before["timeline"]["frame"], 0);
        let picked = run(&mut s, seek(239));
        assert_eq!(picked["timeline"]["frame"], 239);
        assert_eq!(picked["timeline"]["enabled"], true);
        assert_eq!(picked["timeline"]["playing"], false);
        assert_eq!(picked["undo_steps"], before["undo_steps"]);
        assert_eq!(picked["project_revision"], before["project_revision"]);
        for wrong in [
            seek(240),
            seek(1_u64 << 32),
            json!({"action":"seek"}),
            json!({"action":"seek","frame":1,"to_frame":2}),
        ] {
            assert!(s.execute("sue_canvas", &wrong).is_err());
        }
        assert_eq!(s.state(&json!({})).unwrap()["timeline"]["frame"], 239);
        s.execute("sue_action", &json!({"kind":"command","id":"anim.prev"}))
            .unwrap();
        assert_eq!(s.state(&json!({})).unwrap()["timeline"]["frame"], 238);
        assert_eq!(run(&mut s, seek(0))["timeline"]["frame"], 0);
    }

    #[test]
    fn exposure_boundaries_are_exact_preserve_art_and_fail_without_an_edit() {
        let workspace = super::super::super::files::Private::new().unwrap();
        let mut s = Session::boot(&workspace.0, true).unwrap();
        let run = |s: &mut Session, a: Json| s.execute("sue_canvas", &a).unwrap();
        run(&mut s, json!({"action":"new","width":64,"height":32}));
        run(&mut s, json!({"action":"timeline","frames":24}));
        let world = |s: &mut Session, a: Json| s.execute("sue_world", &a).unwrap();
        world(&mut s, json!({"action":"new_camera"}));
        let layer = world(&mut s, json!({"action":"new_plane","name":"Notes"}))["member"].clone();
        let folder =
            world(&mut s, json!({"action":"animate_plane","member":layer}))["member"].clone();
        for frame in [6, 11] {
            world(
                &mut s,
                json!({"action":"new_cel","member":folder,"frame":frame}),
            );
        }
        world(
            &mut s,
            json!({"action":"mark_cel","member":folder,"frame":6,"role":"breakdown"}),
        );
        let before = s.runtime.revision();
        let summary = run(&mut s, json!({"action":"exposures"}));
        assert_eq!(summary["folders"][0]["layer"], folder);
        let show = json!({"action":"exposures","layer":folder});
        let old = run(&mut s, show.clone());
        let row = &old["exposures"][1];
        assert_eq!(row["move_range"], json!([1, 10]));
        assert_eq!(row["role"], "breakdown");
        for (from, to) in [(5, 7), (6, 6), (6, 11), (6, 12), (6, 0), (6, 24), (6, -1)] {
            let args = json!({"action":"move_exposure","layer":folder,"frame":from,"to_frame":to});
            assert!(s.execute("sue_canvas", &args).is_err());
        }
        assert_eq!(s.runtime.revision(), before);
        let history = s.runtime.engine.history.depth();
        run(
            &mut s,
            json!({"action":"move_exposure","layer":folder,"frame":6,"to_frame":4,"if_revision":before}),
        );
        let moved = run(&mut s, show);
        assert_eq!(s.runtime.engine.history.depth(), history + 1);
        assert_eq!(moved["exposures"][0]["last_frame"], 3);
        assert_eq!(moved["exposures"][1]["frame"], 4);
        assert_eq!(moved["exposures"][1]["cel"], row["cel"]);
        assert_eq!(moved["exposures"][1]["role"], "breakdown");
        assert_eq!(moved["exposures"][1]["last_frame"], 10);
        assert_eq!(moved["exposures"][2]["last_frame"], 23);
        assert_eq!(more(0, 81), Some(80));
        assert_eq!(more(usize::MAX, 100), None);
    }
}
