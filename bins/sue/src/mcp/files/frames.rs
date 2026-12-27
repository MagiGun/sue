//! Send a whole shot in one call. Only the previous PNG and its
//! evaluated frame survive the current iteration. No document clone
//! or second session and no temporary directory full of images.

use super::{Answer, Json, Session, json};
use sue_io::zip::ZipWriter;
use sue_model::picture;
use sue_paint::{
    anim,
    composite::{FrameView, RenderOptions},
};

const MAX_FRAMES: u32 = 4096;
const MAX_PIXELS: u64 = 33_554_432;

struct Range {
    first: u32,
    last: u32,
    paper: bool,
}

impl Range {
    fn of(args: &Json, n: u32, play: (u32, u32)) -> Result<Self, String> {
        if args.as_object().is_none_or(|o| {
            o.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "action" | "name" | "frame" | "last_frame" | "paper"
                )
            })
        }) {
            return Err("Use name, frame, last_frame and paper with export_frames.".into());
        }
        let number = |key: &str, default: u32| -> Result<u32, String> {
            let value = args.get(key).map_or(Some(u64::from(default)), Json::as_u64);
            value
                .filter(|&f| f < u64::from(n))
                .map(|f| f as u32)
                .ok_or_else(|| format!("Choose {key} within the timeline."))
        };
        let first = number("frame", play.0)?;
        let last = number("last_frame", play.1)?;
        if first > last || last - first >= MAX_FRAMES {
            return Err(format!(
                "Choose 1 to {MAX_FRAMES} consecutive frames in playback order."
            ));
        }
        let paper = args
            .get("paper")
            .map_or(Some(true), Json::as_bool)
            .ok_or("Use true or false for paper.")?;
        Ok(Self { first, last, paper })
    }
}

/// A number always identifies the original frame in the artist's timeline.
fn entry(frame: u32) -> String {
    format!("{:06}.png", frame + 1)
}

impl Session {
    pub(super) fn export_frames(&self, args: &Json, name: &str) -> Answer {
        if !name.to_ascii_lowercase().ends_with(".zip") {
            return Err("Choose a new .zip filename for a PNG sequence.".into());
        }
        let pic = self.active_picture()?;
        let arena = &self.runtime.engine.world.arena;
        let timeline =
            anim::timeline(arena, pic).ok_or("Make a timeline before exporting frames.")?;
        let n = anim::length(arena, pic);
        let settings = anim::setup::Settings::of(arena, pic);
        let Range { first, last, paper } = Range::of(args, n, settings.range(n))?;
        let [width, height] = picture::size(arena.get_by_id(pic).map_err(super::err)?)
            .ok_or("Missing canvas size.")?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_PIXELS {
            return Err("Use a canvas up to 32 megapixels for a local PNG sequence.".into());
        }
        let mut rendered = 0;
        let mut result = self.publish(name, |out| {
            let mut zip = ZipWriter::new();
            let mut render = FrameView::export_renderer(
                arena,
                pic,
                RenderOptions {
                    paper,
                    drafts: false,
                },
            );
            let mut previous = None;
            let mut png = Vec::new();
            let other = std::io::Error::other;
            for frame in first..=last {
                let view = anim::frame_view(arena, pic, frame, None, Some(true))
                    .ok_or_else(|| other("Could not read the animation frame."))?;
                if previous.as_ref() != Some(&view) {
                    let image = render(&view)
                        .ok_or_else(|| other("Could not render the animation frame."))?;
                    png = sue_io::encode_png(&image).map_err(std::io::Error::other)?;
                    previous = Some(view);
                    rendered += 1;
                }
                zip.add(&entry(frame), &png, true);
                zip.drain_to(out).map_err(std::io::Error::other)?;
            }
            zip.finish_to(out).map_err(std::io::Error::other)?;
            Ok(())
        })?;
        result["frames"] = json!(last - first + 1);
        result["rendered"] = json!(rendered);
        result["fps"] = json!(timeline.rate.as_f64());
        result["size"] = json!([width, height]);
        result["paper"] = json!(paper);
        result["range"] = json!([first, last]);
        result["first_file"] = json!(entry(first));
        result["last_file"] = json!(entry(last));
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_frames_validates_inclusive_ranges_before_opening_a_file() {
        let range = |args| Range::of(&args, 9000, (2, 7));
        let defaults = range(json!({})).unwrap();
        assert_eq!(
            (defaults.first, defaults.last, defaults.paper),
            (2, 7, true)
        );
        for bad in [
            json!({"frame":-1}),
            json!({"frame":4294967297_u64}),
            json!({"frame":6,"last_frame":5}),
            json!({"last_frame":9000}),
            json!({"last_frame":4098}),
            json!({"paper":"no"}),
            json!({"frames":[1,2]}),
        ] {
            assert!(range(bad).is_err())
        }
        assert!(range(json!({"last_frame":4097})).is_ok());
    }

    #[test]
    fn export_frames_preserves_holds_paper_range_and_existing_outputs() {
        let workspace = super::super::Private::new().unwrap();
        let mut session = Session::boot(&workspace.0, true).unwrap();
        let export = json!({"action":"export_frames","name":"Shot.zip","frame":2,"last_frame":4,"paper":false});
        session
            .execute(
                "sue_canvas",
                &json!({"action":"new","width":48,"height":36}),
            )
            .unwrap();
        let output = workspace.0.join("Shot.zip");
        assert!(session.execute("sue_file", &export).is_err());
        assert!(!output.exists());
        session
            .execute(
                "sue_canvas",
                &json!({"action":"timeline","frames":8,"fps":12}),
            )
            .unwrap();
        let before = session.runtime.revision();
        let result = session.execute("sue_file", &export).unwrap();
        assert_eq!(result["range"], json!([2, 4]));
        assert_eq!(result["frames"], 3);
        assert_eq!(result["rendered"], 1);
        assert_eq!(result["size"], json!([48, 36]));
        let contents = std::fs::read(&output).unwrap();
        let pictures = sue_io::zip::read_zip(&contents).unwrap();
        assert_eq!(pictures.len(), 3);
        assert_eq!(pictures[0].0, "000003.png");
        assert_eq!(pictures[2].0, "000005.png");
        assert_eq!(pictures[0].1, pictures[2].1);
        session
            .execute(
                "sue_preview",
                &json!({"name":"Single.png","frame":2,"paper":false}),
            )
            .unwrap();
        assert_eq!(
            pictures[0].1,
            std::fs::read(workspace.0.join("Single.png")).unwrap()
        );
        assert!(session.execute("sue_file", &export).is_err());
        assert_eq!(contents, std::fs::read(output).unwrap());
        assert_eq!(session.runtime.revision(), before);
    }
}
