//! Publish a complete storyboard as an MP4 or AVI movie. Only the
//! private staging path reaches the renderer. Publication is create-only.

use super::{Answer, Json, Session, err, frames::MAX_FRAMES, json, rates};
use sue_paint::{SuePaint, anim::storyboard::Board};

impl Session {
    pub(super) fn export_animatic(&self, args: &Json, name: &str) -> Answer {
        if args.as_object().is_none_or(|obj| {
            obj.keys()
                .any(|key| !matches!(key.as_str(), "action" | "name" | "full" | "sound"))
        }) {
            return Err("Use name, full and sound with export_animatic. The board supplies its rate, camera and picture cuts.".into());
        }
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".avi") && !lower.ends_with(".mp4") {
            return Err("Choose a new .mp4 or .avi filename for an animatic.".into());
        }
        if self.workspace.join(name).try_exists().map_err(err)? {
            return Err("Choose a new output filename.".into());
        }
        let picture = self.active_picture()?;
        let arena = &self.runtime.engine.world.arena;
        let board = Board::open(arena, picture)?;
        board.validate()?;
        if !(1..=MAX_FRAMES).contains(&board.frames()) {
            return Err(format!(
                "Use a storyboard with 1 to {MAX_FRAMES} playback frames."
            ));
        }
        let full = args["full"].as_bool().unwrap_or(true);
        let sound = args["sound"].as_bool().unwrap_or(true);
        let staged = self.root.stage(name)?;
        let result = SuePaint::write_animatic(arena, picture, full, sound, &staged).and_then(
            |(frames, _, audio)| {
                let mut output = self.publish_staged(name, &staged)?;
                output["frames"] = json!(frames);
                output["panels"] = json!(board.panels.len());
                output["sound"] = json!(audio);
                output["full"] = json!(full);
                output["camera"] = json!(board.camera);
                output["rate"] = json!(rates::pair(board.rate()));
                output["fps"] = json!(board.rate().as_f64());
                Ok(output)
            },
        );
        let _ = std::fs::remove_file(&staged);
        result
    }
}
