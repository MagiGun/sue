//! Read and export using the same layered encoders, frame sampler and
//! per-layer conversion reports as interactive File commands.
use super::{Answer, Json, Session, err, filename, json};
use std::io::Write;
use sue_paint::{anim, clip_io, psd_io};
use sue_wm::ArenaEdit;

impl Session {
    pub(super) fn exchange(&self, args: &Json, name: &str) -> Answer {
        if self.workspace.join(name).try_exists().map_err(err)? {
            return Err("Choose a new output filename.".into());
        }
        let pic = self.picture()?;
        let arena = &self.runtime.engine.world.arena;
        let n = anim::length(arena, pic).max(1);
        let frame = if let Some(v) = args.get("frame") {
            Some(
                v.as_u64()
                    .filter(|&i| i < u64::from(n))
                    .ok_or("Frame outside the picture timeline.")? as u32,
            )
        } else {
            anim::timeline(arena, pic).map(|_| anim::setup::Settings::of(arena, pic).range(n).0)
        };
        let extension = name
            .rsplit_once('.')
            .map(|(_, s)| s.to_ascii_lowercase())
            .unwrap_or_default();
        let (bytes, report) = match extension.as_str() {
            "clip" => {
                let (bytes, r) = clip_io::encode_with_report_at(arena, pic, frame)?;
                let line = |l: &clip_io::Line| json!({"name":l.name,"outcome":format!("{:?}",l.outcome),"approximated":l.approximated});
                let native = r.native_timing.map(|value| match value {
                    sue_io::clip::NativeTiming::Changed => "retimed",
                    sue_io::clip::NativeTiming::Identical => "unchanged",
                    sue_io::clip::NativeTiming::NoNative => "sue_only",
                    sue_io::clip::NativeTiming::Unsupported => "unsupported",
                });
                let summary = json!({
                    "native_timing":native,"timing_loss":r.timing_loss,"timing_conflict":r.timing_conflict,
                    "summary":r.summary(),"exact":r.exact(),"canvas_dropped":r.canvas_dropped,
                    "layers":r.lines.iter().take(256).map(line).collect::<Vec<_>>(),
                    "truncated":r.lines.len()>256,"parts":r.parts.iter().map(line).collect::<Vec<_>>()
                });
                (bytes, summary)
            }
            "psd" | "psb" => {
                let (bytes, flags) = psd_io::encode_at(arena, pic, extension == "psb", frame)?;
                let converted = [
                    (flags.text, "text"),
                    (flags.effects, "effects"),
                    (flags.relight, "relight"),
                    (flags.shapes, "shapes"),
                    (flags.objects, "objects"),
                    (flags.adjustments, "adjustments"),
                    (flags.other, "other"),
                ]
                .into_iter()
                .filter_map(|(used, name)| used.then_some(name))
                .collect::<Vec<_>>();
                (
                    bytes,
                    json!({"converted":converted,"animated":anim::timeline(arena,pic).is_some()}),
                )
            }
            _ => return Err("Choose a new .clip, .psd or .psb filename.".into()),
        };
        let mut published = self.publish(name, |out| out.write_all(&bytes))?;
        published["report"] = report;
        published["poster_frame"] = json!(frame.unwrap_or(0));
        Ok(published)
    }

    /// Use the same whole-folder import as the exposure sheet. Validate
    /// before publishing any edit, including the size of the private copy.
    pub(super) fn exchange_sheet(&mut self, args: &Json, name: &str, import: bool) -> Answer {
        let pic = self.active_picture()?;
        let format = anim::SheetFormat::of(std::path::Path::new(name))?;
        if args.as_object().is_none_or(|obj| obj.len() != 2) {
            return Err("Supply just the action and the sheet filename.".into());
        }
        let arena = &self.runtime.engine.world.arena;
        if !import {
            let (bytes, omitted) = format.encode(arena, pic)?;
            let mut result = self.publish(name, |out| out.write_all(&bytes))?;
            result["frames"] = json!(anim::length(arena, pic));
            result["omitted_marks"] = json!(omitted);
            return Ok(result);
        }
        if sue_model::picture::is_locked(arena.get_by_id(pic).map_err(err)?) {
            return Err("The picture is locked.".into());
        }
        let too_large = format!("Use a UTF-8 exposure sheet up to {} bytes.", format.limit());
        if std::fs::symlink_metadata(self.workspace.join(name))
            .map_err(err)?
            .len()
            > format.limit() as u64
        {
            return Err(too_large);
        }
        let target = self.input_copy(name)?;
        let read = || {
            let mut bytes = Vec::new();
            use std::io::Read;
            std::fs::File::open(&target)?
                .take(format.limit() as u64 + 1)
                .read_to_end(&mut bytes)?;
            Ok::<_, std::io::Error>(bytes)
        };
        let bytes = read();
        let _ = std::fs::remove_file(&target);
        let next = format.decode(arena, pic, &bytes.map_err(err)?)?;
        let changed = next.is_some();
        if let Some(edit) = next {
            self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
            self.frames(3);
        }
        Ok(
            json!({"file":name,"changed":changed,"frames":anim::length(&self.runtime.engine.world.arena,pic)}),
        )
    }

    pub(super) fn import_frames(&mut self, args: &Json) -> Answer {
        let pic = self.active_picture()?;
        let list = args["files"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= 4096)
            .ok_or("Supply 1 to 4096 workspace image filenames in playback order.")?;
        let fps = match args.get("fps") {
            None => 12,
            Some(v) => v
                .as_u64()
                .filter(|f| (1..=120).contains(f))
                .ok_or("Expected a rate from 1 to 120 fps.")?,
        };
        let timing = anim::SequenceTiming {
            new_fps: fps as f64,
            retained_bytes: Some(512 * 1024 * 1024),
            hold_identical: args.get("hold_identical").map_or(Ok(false), |v| {
                v.as_bool().ok_or("Expected a boolean for hold_identical.")
            })?,
        };
        let first = filename(list[0].as_str().ok_or("Expected a filename.")?)?;
        let title = if let Some(value) = args.get("name") {
            value
                .as_str()
                .filter(|s| {
                    !s.trim().is_empty()
                        && s.chars().count() <= 128
                        && !s.chars().any(char::is_control)
                })
                .ok_or("Choose a folder name up to 128 characters.")?
        } else {
            first.rsplit_once('.').map_or(first, |(stem, _)| stem)
        };
        let arena = &self.runtime.engine.world.arena;
        let picture = arena.get_by_id(pic).map_err(err)?;
        if sue_model::picture::is_locked(picture) {
            return Err("The picture is locked.".into());
        }
        let mut previous: Option<(&str, (String, sue_core::RasterTile2D))> = None;
        let frames = list.iter().map(|v| {
            let name = filename(v.as_str().ok_or("Expected a filename.")?)?;
            // A held reference needs one private decode. Release the on-disk
            // copy immediately so a long import never accumulates temp images.
            if let Some((old, source)) = &previous
                && *old == name
            {
                return Ok(source.clone());
            }
            let path = self.input_copy(name)?;
            let read = sue_paint::read_cel(&path);
            let _ = std::fs::remove_file(&path);
            let source = read?;
            if timing.hold_identical {
                previous = Some((name, source.clone()));
            }
            Ok(source)
        });
        let label = sue_lang::tr!("paint", "import-pictures", count = list.len());
        let (edit, track) = anim::import_sequence(arena, pic, None, title, frames, timing, &label)?;
        self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
        self.frames(3);
        let arena = &self.runtime.engine.world.arena;
        let sequence = anim::timeline(arena, pic).ok_or("Missing animation timeline.")?;
        let row = sequence.tracks.get(track).ok_or("Missing new track.")?;
        let folder = anim::track_folder(row).ok_or("Missing animation folder.")?;
        Ok(
            json!({"track":track,"folder":folder.to_string(),"frames":list.len(),"drawings":anim::cels(arena,pic,folder).len(),"fps":sequence.rate.as_f64()}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_wm::ShellRequest;

    #[test]
    fn file_exchange_refuses_an_import_on_a_hidden_paint_tab() {
        let mut session = Session::boot(std::path::Path::new("."), true).unwrap();
        session
            .execute(
                "sue_canvas",
                &json!({"action":"new","width":64,"height":64}),
            )
            .unwrap();
        let id = session.picture().unwrap();
        session.request(ShellRequest::Hub);
        assert_eq!(session.picture(), Ok(id));
        let before = session.runtime.revision();
        let refused = session
            .execute(
                "sue_file",
                &json!({"action":"import_frames","files":["missing.png"]}),
            )
            .unwrap_err();
        assert!(refused.contains("Paint workspace"), "{refused}");
        for action in ["export_sheet", "import_sheet"] {
            let err = session
                .execute("sue_file", &json!({"action":action,"name":"test.csv"}))
                .unwrap_err();
            assert!(err.contains("Paint workspace"), "{err}");
        }
        assert_eq!(before, session.runtime.revision());
    }
}
