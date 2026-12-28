//! Native 2D camera folders. Read a shot at its own time without seeking
//! the workspace. Artwork still moves through the protected layer tool.
use super::{Answer, EntityId, Json, Session, Tool, err, json, tool};
use sue_core::{Arena, CHILD, Time};
use sue_model::picture;
use sue_paint::anim::{self, editing::range, motion::Ease, setup, setup::OutputFrame};
use sue_paint::{camera, camera::Camera, doc, three};
use sue_wm::ArenaEdit;

mod report;
#[cfg(test)]
mod tests;

pub(super) fn tool_spec() -> Tool {
    tool(
        "sue_camera2d",
        concat!(
            "List or inspect Paint's 2D camera folders at a zero-based frame without seeking. ",
            "output_quad maps the cropped frame to drawing pixels, clockwise from top left, including enclosing motion. ",
            "new_camera creates an empty root folder. Only the first camera may set the shared output width and height. ",
            "Use the returned camera UUID as folder in sue_layer move for standalone art or a complete unlocked animation folder. Individual cels and World Space members are protected. ",
            "With a timeline, key_camera records center, scale and rotation, sampling omitted values. ",
            "remove_camera_key deletes all camera channels keyed at that exact frame, including pivot and opacity."
        ),
        json!({
            "action":{"enum":["list","inspect","new_camera","key_camera","remove_camera_key"]},
            "camera":{"type":"string","format":"uuid","description":"Camera folder UUID for inspect and key edits."},
            "frame":{"type":"integer","minimum":0,"description":"Required for key edits. Reads default to 0."},
            "offset":{"type":"integer","minimum":0,"description":"Use next_offset for more cameras in list or more key_frames in inspect."},
            "name":{"type":"string","minLength":1,"maxLength":128},
            "width":{"type":"integer","minimum":1,"maximum":doc::MAX_SIDE},
            "height":{"type":"integer","minimum":1,"maximum":doc::MAX_SIDE},
            "x":{"type":"number","minimum":-1000000,"maximum":1000000,"description":"View center X in picture pixels, positive right."},
            "y":{"type":"number","minimum":-1000000,"maximum":1000000,"description":"View center Y in picture pixels, positive down."},
            "scale":{"type":"number","minimum":0.01,"maximum":20,"description":"1 for actual size, 2 for double zoom."},
            "angle":{"type":"number","minimum":-36000,"maximum":36000,"description":"Clockwise camera rotation in degrees."},
            "ease":{"enum":["smooth","linear","hold"],"description":"Outgoing interpolation for newly keyed channels. Defaults to smooth. Existing channels keep their easing."},
            "replace":{"type":"boolean","description":"Set true to overwrite an existing pose at this frame."}
        }),
        &["action"],
        Session::camera2d,
    )
}

fn validate(a: &Json) -> Result<&str, String> {
    let action = a["action"].as_str().ok_or("Supply a camera action.")?;
    let fields: &[&str] = match action {
        "list" => &["frame", "offset"],
        "inspect" => &["camera", "frame", "offset"],
        "new_camera" => &["name", "width", "height"],
        "key_camera" => &[
            "camera", "frame", "x", "y", "scale", "angle", "ease", "replace",
        ],
        "remove_camera_key" => &["camera", "frame"],
        _ => return Err("Unknown 2D camera action.".into()),
    };
    for key in a.as_object().ok_or("Supply camera arguments.")?.keys() {
        if key != "action" && !fields.contains(&key.as_str()) {
            return Err(format!("Unexpected {key} for {action}."));
        }
    }
    if matches!(action, "key_camera" | "remove_camera_key") && a.get("frame").is_none() {
        return Err("Supply a frame for this camera key.".into());
    }
    Ok(action)
}

struct Shot<'a> {
    arena: &'a Arena,
    picture: EntityId,
    canvas: [u32; 2],
    output: OutputFrame,
    frame: u32,
    time: Option<Time>,
    cameras: Vec<EntityId>,
}

impl<'a> Shot<'a> {
    fn read(arena: &'a Arena, picture: EntityId, frame: u64) -> Result<Self, String> {
        let page = arena.get_by_id(picture).map_err(|_| "Open a picture.")?;
        let canvas = picture::size(page)
            .filter(|s| {
                picture::is_picture(page) && s.iter().all(|n| (1..=doc::MAX_SIDE).contains(n))
            })
            .ok_or("Invalid picture dimensions.")?;
        let timeline = anim::timeline(arena, picture);
        let length = timeline.map_or(1, |_| anim::length(arena, picture));
        if frame >= u64::from(length) {
            return Err(format!("Choose a frame from 0 to {}.", length - 1));
        }
        let frame = frame as u32;
        let output =
            OutputFrame::of(arena, picture).unwrap_or_else(|| OutputFrame::filling(canvas));
        let cameras = picture::layers(arena, picture)
            .into_iter()
            .filter(|&id| camera::is_camera(arena, id))
            .collect();
        Ok(Self {
            arena,
            picture,
            canvas,
            output,
            frame,
            cameras,
            time: timeline.map(|seq| camera::time_of(frame, seq.rate)),
        })
    }

    fn camera(&self, a: &Json) -> Result<EntityId, String> {
        a["camera"]
            .as_str()
            .and_then(|s| {
                let id = s.parse::<EntityId>().ok()?;
                (!id.is_nil()
                    && id.to_string().eq_ignore_ascii_case(s)
                    && self.cameras.contains(&id))
                .then_some(id)
            })
            .ok_or_else(|| "Supply a 2D camera UUID from list in the current picture.".into())
    }

    /// Match the camera dialog. Preserve overflow anchors, or retain
    /// the old output center within the available blank margins.
    fn output_for(&self, a: &Json) -> Result<OutputFrame, String> {
        let mut out = self.output;
        let size = match (a["width"].as_u64(), a["height"].as_u64()) {
            (None, None) => return Ok(out),
            (Some(w), Some(h)) => [w, h],
            _ => return Err("Supply both output width and height.".into()),
        };
        if size == out.size.map(u64::from) {
            return Ok(out);
        }
        if !self.cameras.is_empty() {
            return Err("Existing cameras lock the shared output size.".into());
        }
        if size
            .iter()
            .zip(self.canvas)
            .any(|(&n, side)| !(1..=u64::from(side)).contains(&n))
        {
            return Err("The camera output must fit the canvas.".into());
        }
        let size = size.map(|n| n as u32);
        if out.overflow.is_none() {
            let margins = |axis: usize, before: u32| {
                let room = self.canvas[axis] - size[axis];
                let center = i64::from(before) * 2 + i64::from(out.size[axis]);
                let start = ((center - i64::from(size[axis])) / 2).clamp(0, i64::from(room)) as u32;
                [start, room - start]
            };
            let [left, right] = margins(0, out.blank[2]);
            let [top, bottom] = margins(1, out.blank[0]);
            out.blank = [top, bottom, left, right];
        }
        out.size = size;
        Ok(out)
    }

    fn create(&self, a: &Json) -> Result<(EntityId, doc::Edit), String> {
        if self
            .arena
            .get_by_id(self.picture)
            .map_or(true, picture::is_locked)
        {
            return Err("The picture is locked.".into());
        }
        let out = self.output_for(a)?;
        let (default, _) = camera::next_camera(self.arena, self.picture);
        let name = a["name"].as_str().unwrap_or(&default);
        if name.trim().is_empty() || name.chars().count() > 128 || name.contains(char::is_control) {
            return Err("Use a camera name of 1 to 128 printable characters.".into());
        }
        // A root camera cannot inherit the selection's cel or locked folder.
        let (mut edit, id) = camera::new_camera_named(self.arena, self.picture, None, name.trim());
        if OutputFrame::of(self.arena, self.picture) != Some(out) {
            edit = edit.then(out.apply(self.picture));
        }
        Ok((id, edit))
    }

    fn writable(&self, id: EntityId) -> Result<(), &'static str> {
        let arena = self.arena;
        let mut path = vec![id];
        while let Some(&layer) = path.last() {
            if arena.relations().sources(layer, CHILD) != [self.picture] {
                return Err("The camera or its folder is outside the current picture.");
            }
            match arena.relations().sources(layer, doc::MEMBER).as_slice() {
                [] => break,
                [parent] if path.len() <= 32 && doc::is_folder(arena, *parent) => {
                    path.push(*parent)
                }
                _ => return Err("Invalid or excessively deep camera folder membership."),
            }
        }
        if !range::layer_editable(arena, id) {
            return Err("The camera, an enclosing folder, its track or the picture is locked.");
        }
        if !setup::standalone_layer(arena, id)
            || path.iter().any(|&layer| {
                three::world::is_world(arena, layer) || three::world::owner(arena, layer).is_some()
            })
        {
            return Err("Choose a standalone camera outside animation folders and World Space.");
        }
        if let Some(seq) = anim::timeline(arena, self.picture) {
            // A track can expose a drawing even without an animation folder.
            if seq
                .tracks
                .iter()
                .filter(|row| setup::is_cel_track(row))
                .any(|row| {
                    anim::track_folder(row).is_some_and(|folder| path.contains(&folder))
                        || row.clips().iter().any(|clip| path.contains(&clip.source))
                })
            {
                return Err("The camera or its folder is an exposed drawing.");
            }
            let rows = seq
                .tracks
                .iter()
                .filter(|row| setup::is_camera_track(row) && anim::track_folder(row) == Some(id));
            if rows.count() != 1 {
                return Err("Expected one camera track in this timeline.");
            }
        }
        Ok(())
    }

    fn key_edit(&self, id: EntityId, a: &Json) -> Result<doc::Edit, String> {
        let time = self
            .time
            .ok_or("Create a timeline before editing camera keys.")?;
        self.writable(id)?;
        if a["action"] == "remove_camera_key" {
            return camera::delete_key(self.arena, id, time)
                .ok_or_else(|| "There is no camera key at this frame.".into());
        }
        if !["x", "y", "scale", "angle"]
            .iter()
            .any(|&k| a.get(k).is_some())
        {
            return Err("Supply x, y, scale or angle to key a camera pose.".into());
        }
        if a["replace"] != true
            && [camera::X, camera::Y, camera::SCALE, camera::ANGLE]
                .iter()
                .any(|key| camera::keyed(self.arena, id, key, time))
        {
            return Err(
                "A pose is already keyed here. Inspect it first and use replace to overwrite."
                    .into(),
            );
        }
        let mut view = Camera::of(self.arena, id, Some(time), self.canvas);
        let value = |key: &str, old| a[key].as_f64().map_or(old, |n| n as f32);
        view.center = [value("x", view.center[0]), value("y", view.center[1])];
        view.scale = value("scale", view.scale);
        if let Some(degrees) = a["angle"].as_f64() {
            view.angle = degrees.to_radians() as f32;
        }
        let [x, y] = camera::unswung_at(self.arena, id, time, &view);
        if ![x, y, view.scale, view.angle]
            .into_iter()
            .all(f32::is_finite)
        {
            return Err("The sampled camera pose contains a non-finite value.".into());
        }
        let ease = a["ease"]
            .as_str()
            .and_then(Ease::from_name)
            .unwrap_or(Ease::Smooth);
        Ok(camera::key_new(self.arena, id, time, view, ease))
    }
}

impl Session {
    fn camera2d(&mut self, a: &Json) -> Answer {
        let action = validate(a)?;
        let picture = self.active_picture()?;
        let frame = a["frame"].as_u64().unwrap_or(0);
        let offset = usize::try_from(a["offset"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
        let shot = Shot::read(&self.runtime.engine.world.arena, picture, frame)?;
        let (id, edit) = match action {
            "list" => return shot.report(None, offset),
            "inspect" => return shot.report(Some(shot.camera(a)?), offset),
            "new_camera" => shot.create(a)?,
            _ => {
                let id = shot.camera(a)?;
                (id, shot.key_edit(id, a)?)
            }
        };
        self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
        self.frames(3);
        Shot::read(&self.runtime.engine.world.arena, picture, frame)?.report(Some(id), 0)
    }
}
