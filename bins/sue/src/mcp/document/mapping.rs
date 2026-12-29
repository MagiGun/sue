//! The same main canvas, clip and point scale that receive sue_ui input.
use super::*;
use egui::Rect;
use sue_paint::view::CanvasInput;

fn bounds(r: Rect) -> [f32; 4] {
    [r.left(), r.top(), r.right(), r.bottom()]
}

impl Session {
    pub(super) fn canvas_mapping(
        &self,
        status: &mut Json,
        pic: EntityId,
    ) -> Result<(), &'static str> {
        if self.runtime.shell.page() != Some(&self.paint) {
            return Err("Open the Paint workspace to use canvas coordinates.");
        }
        if self.runtime.pending_pick().is_some()
            || self.runtime.applets.captures_keys()
            || self.runtime.applets.holds_preview()
            || self.ctx.memory(|m| m.top_modal_layer().is_some())
            || egui::Popup::is_any_open(&self.ctx)
        {
            return Err("Finish the active edit or close the open dialog first.");
        }
        if status["timeline"]["playing"] == true {
            return Err("Stop playback before targeting a picture point.");
        }
        let arena = &self.runtime.engine.world.arena;
        // A camera added in a different take still transforms this picture,
        // even if the active timeline never had a row for its folder.
        if anim::timeline(arena, pic).is_some()
            && (!anim::setup::Playback::of(arena, pic).render_camera
                || status["timeline"]["enabled"] == false)
            && picture::layers(arena, pic)
                .into_iter()
                .any(|id| sue_paint::camera::is_camera(arena, id))
        {
            return Err(
                "Enable the timeline and Render 2D Camera to target rendered picture points.",
            );
        }
        let frame = status["timeline"]["frame"].as_u64();
        let input = CanvasInput::current(&self.ctx, arena, pic)
            .filter(|input| frame.is_none_or(|f| f == u64::from(input.frame)))
            .ok_or(concat!(
                "Use the active main canvas in its normal drawing view. ",
                "After changes, call sue_ui wait then read sue_state again."
            ))?;
        let scale = self.ctx.pixels_per_point();
        let clip = self.window_rect().intersect(input.clip * scale);
        // Forward produces window pixels. Inverse consumes them, so only its
        // input axes change; its translation is already in picture pixels.
        let (forward, inverse) = input.transforms();
        let forward = forward.map(|row| row.map(|n| n * f64::from(scale)));
        let inverse = inverse.map(|[a, b, c]| [a / f64::from(scale), b / f64::from(scale), c]);
        if !clip.is_positive()
            || forward
                .iter()
                .chain(&inverse)
                .flatten()
                .any(|v| !v.is_finite())
        {
            return Err("Fit the picture to a visible canvas and read sue_state again.");
        }
        let view = input.view;
        let pan = view.pan * scale;
        status["canvas_bounds"] = json!(bounds(clip));
        status["canvas_transform"] = json!({
            "picture_to_ui":forward,"ui_to_picture":inverse,
            "viewport":bounds(input.viewport * scale),"zoom":view.zoom,"pan":[pan.x,pan.y],
            "rotation_degrees":view.rotation,"flip_h":view.flip_h,"flip_v":view.flip_v,
            "coordinates":"Each row [a,b,c] gives a*x + b*y + c. Map picture pixel centers at [column+0.5,row+0.5] to sue_ui points. Use only points inside canvas_bounds [left,top,right,bottom] clear of floating controls. Refresh after view changes."
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::files::Private;
    use super::*;

    fn new_picture(s: &mut Session) -> Json {
        s.execute(
            "sue_canvas",
            &json!({"action":"new","width":64,"height":48,"transparent":true}),
        )
        .unwrap()
    }

    fn command(s: &mut Session, id: &str) {
        s.execute("sue_action", &json!({"id":id})).unwrap();
    }

    fn state(s: &mut Session) -> Json {
        s.execute("sue_state", &json!({})).unwrap()
    }

    fn apply(rows: &Json, x: f64, y: f64) -> [f64; 2] {
        [0_usize, 1].map(|i| {
            let row = &rows[i];
            row[0].as_f64().unwrap() * x + row[1].as_f64().unwrap() * y + row[2].as_f64().unwrap()
        })
    }

    #[test]
    fn reported_pixel_center_reaches_the_native_select_layer_gesture() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        let art = new_picture(&mut s)["layer"].clone();
        s.execute(
            "sue_path",
            &json!({"layer":art,"paths":[
                {"d":"M40 30 L41 30 41 31 40 31 Z","fill":"#0499de"}
            ]}),
        )
        .unwrap();
        let clear = s
            .execute("sue_canvas", &json!({"action":"layer","name":"Clear"}))
            .unwrap()["layer"]
            .clone();
        s.execute("sue_layer", &json!({"action":"select","layer":clear}))
            .unwrap();
        for id in ["tool.hand", "view.double", "view.rotate_90", "view.flip_h"] {
            command(&mut s, id);
        }
        let before = state(&mut s);
        let [x, y] = apply(&before["canvas_transform"]["picture_to_ui"], 32., 24.);
        s.execute(
            "sue_ui",
            &json!({"action":"drag","x":x,"y":y,"to_x":x+35.,"to_y":y-21.}),
        )
        .unwrap();
        let placed = state(&mut s);
        assert_eq!(placed, state(&mut s));
        assert_eq!(placed["active_layer"], clear);
        let map = &placed["canvas_transform"];
        assert_eq!(map["zoom"], 2.);
        assert_eq!(map["rotation_degrees"], 90.);
        assert_eq!(map["flip_h"], true);
        assert_ne!(map["pan"], before["canvas_transform"]["pan"]);
        let [moved_x, moved_y] = apply(&map["picture_to_ui"], 32., 24.);
        assert!((moved_x - x - 35.).abs() < 0.001 && (moved_y - y + 21.).abs() < 0.001);
        let input =
            CanvasInput::current(&s.ctx, &s.runtime.engine.world.arena, s.picture().unwrap())
                .unwrap();
        let scale = s.ctx.pixels_per_point();
        assert_eq!(map["viewport"], json!(bounds(input.viewport * scale)));
        let center = input
            .view
            .to_screen(input.viewport, [64, 48], egui::pos2(32., 24.))
            * scale;
        assert!(center.distance(egui::pos2(moved_x as f32, moved_y as f32)) < 0.001);
        let [x, y] = apply(&map["picture_to_ui"], 40.5, 30.5);
        let [u, v] = apply(&map["ui_to_picture"], x, y);
        assert!((u - 40.5).abs() < 1e-6 && (v - 30.5).abs() < 1e-6);
        s.execute(
            "sue_ui",
            &json!({"action":"click","ctrl":true,"shift":true,"x":x,"y":y}),
        )
        .unwrap();
        let after = state(&mut s);
        assert_eq!(after["active_layer"], art);
        assert_eq!(after["undo_steps"], placed["undo_steps"]);
    }

    #[test]
    fn listed_window_bounds_and_control_handles_hit_the_same_dialog_button() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        let picture = new_picture(&mut s)["picture"].clone();
        let cancel = sue_lang::text("paint", "cancel");
        for by_handle in [true, false] {
            command(&mut s, "file.new");
            let page = s
                .execute("sue_ui", &json!({"action":"list","query":cancel}))
                .unwrap();
            let button = page["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["label"] == cancel && item["enabled"] == true)
                .expect("New has an enabled Cancel button");
            let click = if by_handle {
                json!({"action":"click","control":button["control"]})
            } else {
                let [x0, y0, x1, y1]: [f64; 4] =
                    serde_json::from_value(button["bounds"].clone()).unwrap();
                json!({"action":"click","x":(x0+x1)/2.,"y":(y0+y1)/2.})
            };
            s.execute("sue_ui", &click).unwrap();
            let after = state(&mut s);
            assert!(after["canvas_bounds"].is_array());
            assert_eq!(after["picture"], picture);
        }
    }

    #[test]
    fn same_picture_tiled_twice_uses_only_the_focused_view() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        new_picture(&mut s);
        for id in ["window.new", "window.tile", "view.flip_v"] {
            command(&mut s, id);
        }
        let right = state(&mut s);
        command(&mut s, "window.next_tab");
        let left = state(&mut s);
        assert_eq!(left["picture"], right["picture"]);
        assert_eq!(left["canvas_transform"]["flip_v"], false);
        assert_eq!(right["canvas_transform"]["flip_v"], true);
        assert!(
            left["canvas_bounds"][2].as_f64().unwrap()
                <= right["canvas_bounds"][0].as_f64().unwrap()
        );
        command(&mut s, "file.new");
        let blocked = state(&mut s);
        assert!(blocked.get("canvas_transform").is_none());
        assert!(blocked["canvas_unavailable"].is_string());
    }

    #[test]
    fn stale_geometry_waits_for_a_pass_for_the_right_picture() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        let original = new_picture(&mut s);
        let first = s.picture().unwrap();
        let second = new_picture(&mut s);
        assert_ne!(second["picture"], original["picture"]);
        assert!(CanvasInput::current(&s.ctx, &s.runtime.engine.world.arena, first).is_none());
        let id = second["layer"]
            .as_str()
            .unwrap()
            .parse::<EntityId>()
            .unwrap();
        s.context(|cx| cx.apply(ArenaEdit(doc::set(id, picture::LOCKED, true))))
            .unwrap();
        let stale = state(&mut s);
        assert!(stale.get("canvas_transform").is_none());
        assert!(stale.get("canvas_bounds").is_none());
        s.frames(2);
        let refreshed = state(&mut s);
        assert!(refreshed["canvas_transform"].is_object());
        assert_eq!(refreshed["revision"], stale["revision"]);
        s.ctx
            .run_ui(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        assert!(state(&mut s).get("canvas_transform").is_none());
    }

    #[test]
    fn camera_edit_coordinates_are_not_exposed_as_rendered_picture_points() {
        let root = Private::new().unwrap();
        let mut s = Session::boot(&root.0, true).unwrap();
        new_picture(&mut s);
        s.execute("sue_canvas", &json!({"action":"timeline","frames":5}))
            .unwrap();
        s.execute(
            "sue_camera2d",
            &json!({"action":"new_camera","width":32,"height":24}),
        )
        .unwrap();
        let picture = s.picture().unwrap();
        let settings = anim::setup::Playback {
            render_camera: false,
            ..Default::default()
        };
        s.context(|cx| cx.apply(ArenaEdit(settings.apply(picture))))
            .unwrap();
        s.frames(2);
        let edit = state(&mut s);
        assert!(edit.get("canvas_transform").is_none());
        assert!(
            edit["canvas_unavailable"]
                .as_str()
                .unwrap()
                .contains("Render 2D Camera")
        );
        let arena = &s.runtime.engine.world.arena;
        let seq = anim::timeline(arena, picture).unwrap();
        let row = seq
            .tracks
            .iter()
            .position(anim::setup::is_camera_track)
            .unwrap();
        let without_row = anim::without_track(seq, row);
        let remove = anim::set(picture, without_row, "Remove camera row");
        s.context(|cx| cx.apply(ArenaEdit(remove))).unwrap();
        s.frames(2);
        let other = state(&mut s);
        assert_eq!(other["canvas_unavailable"], edit["canvas_unavailable"]);
        assert!(other.get("canvas_bounds").is_none());
        assert!(other.get("canvas_transform").is_none());
    }
}
