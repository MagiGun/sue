//! Ordered key edits on a temporary rig. Only the enclosing apply saves it.
use super::*;

pub(super) const OPS: [&str; 4] = ["insert", "replace", "shift", "delete"];

fn integer(value: &Json, name: &str, max: u32) -> Result<u32, String> {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| format!("Use a whole number from 1 to {max} for {name}."))
}

pub(super) fn overrides(a: &Json) -> bool {
    ["quick", "recall", "pose", "perform"]
        .iter()
        .any(|k| a.get(*k).is_some())
}

impl Draft {
    pub(super) fn edit_take(&mut self, a: &Json) -> Result<(), String> {
        fields(a, &["fps", "frames", "keys"])?;
        if a.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err("Set take fps, frames or keys.".into());
        }
        let take = &mut self.rig.take;
        let fps = a
            .get("fps")
            .map_or(Ok(take.fps()), |v| integer(v, "fps", Take::MAX_FPS))?;
        let frames = a.get("frames").map_or(Ok(take.frames()), |v| {
            integer(v, "frames", Take::MAX_FRAMES)
        })?;
        // Expand before inserting. Shrink last so a proposal may explicitly
        // move or delete the keys that would otherwise be truncated.
        let grow = frames > take.frames();
        if grow {
            take.configure(fps, frames)?;
        }
        if let Some(keys) = a.get("keys") {
            let max = Take::MAX_FRAMES as usize;
            let keys = keys
                .as_array()
                .filter(|k| (1..=max).contains(&k.len()))
                .ok_or_else(|| format!("Supply 1 to {max} take key edits."))?;
            for (i, key) in keys.iter().enumerate() {
                self.edit_key(key)
                    .map_err(|e| format!("take.keys[{i}] {e}"))?;
            }
        }
        if !grow {
            self.rig.take.configure(fps, frames)?;
        }
        Ok(())
    }

    fn edit_key(&mut self, a: &Json) -> Result<(), String> {
        let limit = self.rig.take.frames();
        let frame = integer(&a["frame"], "frame", limit)?;
        match a["op"].as_str() {
            Some("insert" | "replace") => {
                fields(a, &["op", "frame", "ease", "quick", "recall", "pose"])?;
                let (base, ease) = match (a["op"] == "insert", self.rig.take.key(frame)) {
                    (true, None) => (self.rig.pose, Ease::Smooth),
                    (false, Some(key)) => key,
                    (true, Some(_)) => {
                        return Err(format!(
                            "Frame {frame} has a key. Use replace to change it."
                        ));
                    }
                    (false, None) => {
                        return Err(format!("Frame {frame} has no key. Use insert to add one."));
                    }
                };
                let ease = match a.get("ease") {
                    None => ease,
                    Some(v) => v
                        .as_str()
                        .and_then(Ease::from_name)
                        .ok_or("Choose smooth, linear or hold for ease.")?,
                };
                let pose = self.resolve_pose(a, base)?;
                self.rig.take.put(frame, pose, ease)
            }
            Some("shift") => {
                fields(a, &["op", "frame", "to"])?;
                let to = integer(&a["to"], "to", limit)?;
                self.rig.take.shift(frame, to)
            }
            Some("delete") => {
                fields(a, &["op", "frame"])?;
                if !self.rig.take.remove(frame) {
                    return Err(format!("Frame {frame} has no key to delete."));
                }
                Ok(())
            }
            _ => Err("Choose insert, replace, shift or delete for op.".into()),
        }
    }

    // Only previews and still exports can supply a playhead. Their disposable
    // pose drives the image, full-size samples and posed mesh report together.
    pub(super) fn sample_frame(&mut self, a: &Json) -> Result<(), String> {
        if let Some(value) = a.get("frame") {
            if overrides(a) || a.get("save_expression").is_some() {
                return Err("Use frame by itself or place pose choices inside take keys.".into());
            }
            let frame = value
                .as_f64()
                .filter(|v| v.is_finite() && *v >= 1.)
                .ok_or("Use a frame of 1 or later.")?;
            self.rig.pose = self.rig.pose_at_frame(frame);
        }
        Ok(())
    }
}
