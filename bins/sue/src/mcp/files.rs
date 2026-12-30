//! All native edits target private session files. The client can publish
//! a new file under its workspace, never replace an existing drawing.
mod animatic;
mod exchange;
mod frames;
use super::*;
use std::fs::{self, OpenOptions};
use std::io::Write;

pub(super) struct Private(pub PathBuf);
impl Private {
    pub(super) fn new() -> Result<Self, String> {
        let path = std::env::temp_dir().join(format!("sue-local-{}", EntityId::new()));
        fs::create_dir(&path).map_err(err)?;
        Ok(Self(path))
    }
    fn stage(&self, name: &str) -> Result<PathBuf, String> {
        let dir = self.0.join(EntityId::new().to_string());
        fs::create_dir(&dir).map_err(err)?;
        Ok(dir.join(name))
    }
}
impl Drop for Private {
    fn drop(&mut self) {
        // This exact path was newly created above. No client-provided
        // directory or existing profile is ever passed to removal.
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn tool_spec() -> Tool {
    tool(
        "sue_file",
        "List workspace inputs, open a private copy, drop an image into the current canvas (or 2 to 4096 pictures together via files for Import Pictures review) or a .suebrush or .suepack for review with sue_ui. Drop one .sut, .abr, .gbr or .gih to install brushes in the private session. Check brush_import for counts and the picked tool even when changed is false. Save a new .sue checkpoint, export a new .clip/.psd/.psb with a frame preview and conversion report, import_frames from files in playback order, export_frames as a .zip of full-resolution PNGs or export_movie as .avi, .mp4 where supported or .mov (MOV for editing, which editing programs read as Apple ProRes: 422 HQ, or 4444 with transparency when paper is false) (up to 4096 frames, playback range and timeline rate by default), export_animatic for a full-size or review AVI, export_sheet or import_sheet (.csv or .xdts), or answer/cancel the pending file picker. CSV frame numbers start at 1. XDTS uses zero-based frames for drawing timing, marks, dialogue and camera cues. Use preview to choose an XDTS table or check export omissions. Inspect cues with sue_sheet. CSV replaces listed drawing tracks, empty entries hold and x clears. Use single filenames. Native Save works in private storage. Use this tool to publish a copy before disconnecting.",
        json!({
            "action":{"enum":["list","open","drop","save","export","import_frames","export_frames","export_movie","export_animatic","export_sheet","import_sheet","answer","cancel"]},"name":{"type":"string"},
            "x":{"type":"number"},"y":{"type":"number"},
            "frame":{"type":"integer","minimum":0,"description":"Zero-based preview frame on export or first frame on export_frames and export_movie. Defaults to the playback range start."},
            "last_frame":{"type":"integer","minimum":0,"description":"Inclusive zero-based end of export_frames and export_movie. Defaults to the playback range end."},
            "paper":{"type":"boolean","description":"Include paper on export_frames. Defaults to true."},
            "crop":{"type":"boolean","description":"Use the animation output rectangle on export_frames. Defaults to true. Use false to retain overflow."},
            "camera":{"type":"boolean","description":"Render 2D camera motion on export_frames and export_movie. Defaults to true."},
            "sound":{"type":"boolean","description":"Include audio on export_movie or export_animatic when present. Defaults to true."},
            "full":{"type":"boolean","description":"For export_animatic, render the full output frame or canvas. False requests a preview up to 640 by 360. Defaults to true."},
            "fps":{"type":"number","minimum":1,"maximum":240,"description":"Whole fps or 23.976, 29.97, 59.94. Omit to export at the timeline rate. For import_frames use 1 to 120 fps for a new timeline, default 12. Use rate for another exact fraction."},
            "rate":rates::schema(),
            "files":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":4096,"description":"For import_frames, list filenames in playback order and use name for the animation folder. For drop, list 2 to 4096 picture files up to 512 MiB combined and omit name."},
            "preview":{"type":"boolean","description":"On import_sheet or export_sheet validate without editing or publishing. For multi-table XDTS input list tables before choosing one."},
            "table":{"type":"integer","minimum":0,"description":"Zero-based XDTS table index on import_sheet. Required to import one of several tables."},
            "table_offset":{"type":"integer","minimum":0,"description":"For import_sheet with preview, page the XDTS table list using next_offset."},
            "if_source":{"type":"string","description":"On import_sheet reject changed file contents using the preview's source_stamp."},
            "allow_omissions":{"type":"boolean","description":"Set true on export_sheet only after reviewing omitted drawing marks or cue columns."},
            "hold_identical":{"type":"boolean","description":"Retain one drawing per consecutive run of identical frames."}
        }),
        &["action"],
        Session::file,
    )
}

pub(super) fn filename(name: &str) -> Result<&str, String> {
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if name.is_empty()
        || name.len() > 190
        || name.starts_with('.')
        || name.ends_with([' ', '.'])
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.chars().any(char::is_control)
        || matches!(
            base.as_str(),
            "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
        )
        || ["COM", "LPT"].iter().any(|p| {
            base.strip_prefix(p)
                .is_some_and(|s| s.chars().count() == 1 && s.chars().all(char::is_numeric))
        })
    {
        return Err("Use a simple filename in the configured workspace.".into());
    }
    Ok(name)
}

const MAX_INPUT: u64 = 512 * 1024 * 1024;

fn drop_names(args: &Json) -> Result<Vec<&str>, String> {
    if let Some(files) = args.get("files") {
        if args.get("name").is_some() {
            return Err("Use name for one file or files for a group.".into());
        }
        let files = files
            .as_array()
            .filter(|v| (2..=4096).contains(&v.len()))
            .ok_or("Use files for 2 to 4096 pictures. For one file, use name.")?;
        files
            .iter()
            .map(|item| {
                let name = filename(item.as_str().ok_or("Supply filenames only.")?)?;
                if !sue_paint::opens_picture(Path::new(name)) {
                    return Err("Only pictures can be dropped as a group.".into());
                }
                Ok(name)
            })
            .collect()
    } else {
        let name = filename(args["name"].as_str().ok_or("Supply a filename.")?)?;
        if name.to_ascii_lowercase().ends_with(".sue") {
            return Err("Open projects in a fresh session.".into());
        }
        Ok(vec![name])
    }
}

impl Session {
    pub(super) fn picker(&self) -> Option<Json> {
        self.runtime.pending_pick().map(|p|json!({
            "title":p.title,"purpose":p.purpose,"save_as":p.save_as,"extensions":p.extensions,"folder":p.folders
        }))
    }

    fn input_path(&self, name: &str) -> Result<(PathBuf, u64), String> {
        let path = self.workspace.join(filename(name)?);
        let metadata = fs::symlink_metadata(&path).map_err(err)?;
        if !metadata.is_file()
            || !fs::canonicalize(&path)
                .map_err(err)?
                .starts_with(&self.workspace)
            || metadata.len() > MAX_INPUT
        {
            return Err("Use a regular workspace file up to 512 MiB.".into());
        }
        Ok((path, metadata.len()))
    }
    fn input_copy(&self, name: &str) -> Result<PathBuf, String> {
        let (path, _) = self.input_path(name)?;
        let private = self.root.stage(name)?;
        fs::copy(path, &private).map_err(err)?;
        Ok(private)
    }
    pub(super) fn publish(
        &self,
        name: &str,
        write: impl FnOnce(&mut fs::File) -> io::Result<()>,
    ) -> Answer {
        let output = self.workspace.join(filename(name)?);
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)
            .map_err(err)?;
        if let Err(e) = write(&mut out).and_then(|_| out.flush()) {
            drop(out);
            let _ = fs::remove_file(output);
            return Err(err(e));
        }
        Ok(json!({"file":name,"bytes":out.metadata().map_err(err)?.len()}))
    }
    fn drop_inputs(&mut self, a: &Json) -> Answer {
        self.picture()?;
        let names = drop_names(a)?;
        // Resolve every workspace entry and check the total before staging
        // any file. Never let a rejected batch send a partial drop.
        let mut budget = MAX_INPUT;
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            let (path, size) = self.input_path(name)?;
            budget = budget
                .checked_sub(size)
                .ok_or("Drop up to 512 MiB of pictures at once.")?;
            files.push((name, path));
        }
        let mut staged = Vec::with_capacity(files.len());
        let mut remaining = MAX_INPUT;
        for (name, source) in files {
            let target = self.root.stage(name)?;
            let bytes = fs::copy(source, &target).map_err(err)?;
            remaining = remaining
                .checked_sub(bytes)
                .ok_or("The selected files grew beyond 512 MiB.")?;
            staged.push(target);
        }
        let drop = self.drop_on_canvas(staged, a)?;
        let mut state = self.state(&json!({}))?;
        if drop.pending_review {
            state["pending_review"] = true.into();
        }
        if let Some(import) = drop.brush_import {
            state["brush_import"] = json!({
                "serial":import.serial, "file":import.file, "added":import.added,
                "skipped":import.skipped, "preview":import.preview,
                "missing":import.missing, "temporary":import.temporary,
                "tool":import.tool, "picked":import.picked
            });
        }
        Ok(state)
    }

    fn file(&mut self, a: &Json) -> Answer {
        let action = a["action"].as_str().unwrap_or_default();
        if !matches!(action, "import_sheet" | "export_sheet")
            && [
                "table",
                "table_offset",
                "if_source",
                "preview",
                "allow_omissions",
            ]
            .iter()
            .any(|&key| a.get(key).is_some())
        {
            return Err("Use sheet arguments only with import_sheet or export_sheet.".into());
        }
        if (a.get("fps").is_some() || a.get("rate").is_some())
            && !matches!(action, "import_frames" | "export_frames" | "export_movie")
        {
            return Err(
                "Use fps or rate with import_frames, export_frames or export_movie.".into(),
            );
        }
        if a.get("sound").is_some() && !matches!(action, "export_movie" | "export_animatic") {
            return Err("Use sound with export_movie or export_animatic.".into());
        }
        if a.get("full").is_some() && action != "export_animatic" {
            return Err("Use full with export_animatic.".into());
        }
        if action == "list" {
            let mut names = fs::read_dir(&self.workspace)
                .map_err(err)?
                .flatten()
                .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|f| f.file_name().into_string().ok())
                .filter(|n| filename(n).is_ok())
                .take(201)
                .collect::<Vec<_>>();
            names.sort();
            let more = names.len() > 200;
            names.truncate(200);
            return Ok(json!({"files":names,"truncated":more}));
        }
        if action == "cancel" {
            return Ok(json!({"cancelled":self.runtime.cancel_pick()}));
        }
        if action == "drop" {
            if self.runtime.pending_pick().is_some() {
                return Err("Answer or cancel the pending file choice first.".into());
            }
            return self.drop_inputs(a);
        }
        if action == "import_frames" && self.runtime.pending_pick().is_none() {
            return self.import_frames(a);
        }
        let name = filename(a["name"].as_str().ok_or("Supply a filename.")?)?;
        if let Some(pick) = self.runtime.pending_pick() {
            if action != "answer" {
                return Err("Answer or cancel the pending file choice first.".into());
            }
            if pick.folders {
                return Err("Directory picker unavailable. Cancel it to continue.".into());
            }
            let save = pick.save_as.is_some();
            if save && self.workspace.join(name).try_exists().map_err(err)? {
                return Err("Choose a new output filename.".into());
            }
            let staged = if save {
                self.root.stage(name)?
            } else {
                self.input_copy(name)?
            };
            self.runtime
                .answer_pick(&staged, self.painter.upload(), self.now);
            self.runtime.finish_jobs_now();
            self.frames(6);
            if save {
                // A Paint export can still be encoding after the save
                // queue drains. Publish only the completed private file.
                if await_export(&mut self.runtime.transfers, &staged)? {
                    self.frames(2);
                }
                return self.publish_staged(name, &staged);
            }
            return self.state(&json!({}));
        }
        match action {
            "export_frames" | "export_movie" => self.export_frames(a, name),
            "export_animatic" => self.export_animatic(a, name),
            "export_sheet" | "import_sheet" => {
                self.exchange_sheet(a, name, action == "import_sheet")
            }
            "open" => {
                let before = self.runtime.revision();
                let target = self.input_copy(name)?;
                if name.to_lowercase().ends_with(".sue") {
                    if self.picture().is_ok() {
                        return Err(
                            "Open a .sue project in a fresh session to preserve current work."
                                .into(),
                        );
                    }
                    let bytes = fs::read(&target).map_err(err)?;
                    self.runtime.open_project(&target, &bytes)?;
                    self.runtime
                        .open_first_page(None, self.painter.upload(), self.now);
                } else {
                    self.runtime
                        .open_path(&target, self.painter.upload(), self.now);
                }
                self.runtime.finish_jobs_now();
                self.frames(8);
                if name.to_ascii_lowercase().ends_with(".suepack")
                    && self.runtime.applets.captures_keys()
                {
                    let mut state = self.state(&json!({}))?;
                    state["pending_review"] = true.into();
                    return Ok(state);
                }
                if self.runtime.revision() == before
                    && self.runtime.project() != Some(target.as_path())
                {
                    return Err(self
                        .runtime
                        .shell
                        .message()
                        .filter(|(_, error)| *error)
                        .map_or("No file was opened.", |(text, _)| text)
                        .to_owned());
                }
                self.state(&json!({}))
            }
            "export" => self.exchange(a, name),
            "save" => {
                if !name.to_lowercase().ends_with(".sue") {
                    return Err("Choose a new .sue filename.".into());
                }
                if self.workspace.join(name).try_exists().map_err(err)? {
                    return Err("Choose a new output filename.".into());
                }
                let staged = self.root.stage(name)?;
                self.runtime.save_project_to(&staged)?;
                self.publish_staged(name, &staged)
            }
            _ => Err("No file choice pending.".into()),
        }
    }
    fn publish_staged(&self, name: &str, path: &Path) -> Answer {
        let mut file = fs::File::open(path)
            .map_err(|_| "No output was produced for that choice.".to_string())?;
        self.publish(name, |out| io::copy(&mut file, out).map(|_| ()))
    }
}

/// Each picker answer gets a fresh staging directory. Match the full
/// path so unrelated work, even with the same basename, never blocks it.
fn await_export(transfers: &mut sue_wm::Transfers, path: &Path) -> Result<bool, String> {
    use sue_wm::{TransferKind, TransferState};
    let Some(id) = transfers
        .list()
        .iter()
        .find(|t| t.kind == TransferKind::Export && t.path.as_deref() == Some(path))
        .map(|t| t.id)
    else {
        return Ok(false);
    };
    loop {
        transfers.poll();
        match transfers.get(id).map(|t| &t.state) {
            Some(TransferState::Running(_)) => {
                std::thread::sleep(std::time::Duration::from_millis(8));
            }
            Some(TransferState::Done) => return Ok(true),
            Some(TransferState::Failed(why)) => return Err(format!("Export failed: {why}")),
            Some(TransferState::Cancelled) => return Err("Export was cancelled.".into()),
            None => return Err("Export status was lost.".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn picker_waits_for_its_export_and_reports_the_actual_worker_failure() {
        use std::path::Path;
        use sue_wm::{TransferKind, Transfers};
        let mut jobs = Transfers::default();
        let first = Path::new("a/shot.avi");
        let second = Path::new("b/shot.avi");
        jobs.spawn_noticed(TransferKind::Export, "shot.avi", Some(first.into()), |_| {
            Err("no space".to_owned())
        });
        assert_eq!(super::await_export(&mut jobs, second), Ok(false));
        let id = jobs.spawn_noticed(
            TransferKind::Export,
            "shot.avi",
            Some(second.into()),
            |_| Ok(()),
        );
        assert_eq!(super::await_export(&mut jobs, second), Ok(true));
        assert!(jobs.get(id).unwrap().finished());
        assert!(
            super::await_export(&mut jobs, first)
                .unwrap_err()
                .contains("no space")
        );
    }

    #[test]
    fn brush_drop_reports_each_install_without_reusing_results_or_adding_undo() {
        use super::{Private, Session, fs};
        use serde_json::json;
        use sue_io::brushes::sut;
        use sue_model::{
            BrushPreset,
            brush::{EngineKind, Pick, PictureRef, Spacing, TipSource, param},
        };

        let root = Private::new().unwrap();
        let mut preset = BrushPreset::new("Kite Reed");
        let rgba = (0..64)
            .flat_map(|i| [0u8, 0, 0, if i % 8 == i / 8 { 255 } else { 0 }])
            .collect::<Vec<_>>();
        let png = sue_io::encode_png_rgba(8, 8, &rgba).unwrap();
        let hash = sut::sha256(&png);
        preset.engine = EngineKind::Dab;
        preset.spacing = Spacing::Ratio;
        preset.set(param::SIZE, 24.).set(param::SPACING, 0.08);
        preset.tip = TipSource::Images {
            pictures: vec![PictureRef::Hash(hash)],
            pick: Pick::Sequence,
            keep_colors: false,
        };
        let bytes = sut::export(&preset, &|id| (*id == hash).then(|| png.clone())).unwrap();
        let path = root.0.join("Nib.SUT");
        fs::write(&path, &bytes).unwrap();
        for name in ["A.png", "B.png"] {
            fs::write(root.0.join(name), &png).unwrap();
        }

        let mut session = Session::boot(&root.0, true).unwrap();
        session
            .execute(
                "sue_canvas",
                &json!({"action":"new","width":432,"height":320}),
            )
            .unwrap();
        session.frames(9);
        let before = session.execute("sue_state", &json!({})).unwrap();
        let drop = json!({"action":"drop","name":"Nib.SUT"});
        let installed = session.execute("sue_file", &drop).unwrap();
        let receipt = &installed["brush_import"];
        assert_eq!(receipt["file"], "Nib.SUT");
        assert_eq!(receipt["added"], 1);
        for field in ["skipped", "missing", "preview", "temporary"] {
            assert_eq!(receipt[field], 0, "{field}");
        }
        assert_eq!(receipt["picked"], "Kite Reed");
        assert!(receipt["tool"].as_str().is_some_and(|id| !id.is_empty()));
        assert!(installed.get("pending_review").is_none());
        assert_eq!(installed["changed"], false);
        assert_eq!(installed["project_revision"], before["project_revision"]);
        assert_eq!(installed["undo_steps"], before["undo_steps"]);

        // Repeat under the very same name. Neither a matching old file name
        // nor an unchanged shell message may turn a failed drop into success.
        fs::write(&path, b"not a brush").unwrap();
        for _ in 0..2 {
            assert!(session.execute("sue_file", &drop).is_err());
        }
        fs::write(&path, bytes).unwrap();
        let again = session.execute("sue_file", &drop).unwrap();
        assert_eq!(
            again["brush_import"]["serial"].as_u64().unwrap(),
            receipt["serial"].as_u64().unwrap() + 1
        );
        assert_eq!(again["brush_import"]["added"], 1);
        assert_eq!(again["undo_steps"], before["undo_steps"]);

        // Grouped pictures open a pending review. Cancelling it and dropping
        // one picture must not claim another palette installation.
        let pending = session
            .execute(
                "sue_file",
                &json!({"action":"drop","files":["A.png","B.png"]}),
            )
            .unwrap();
        assert_eq!(pending["pending_review"], true);
        assert!(pending.get("brush_import").is_none());
        session
            .execute("sue_ui", &json!({"action":"key","key":"Escape"}))
            .unwrap();
        let placed = session
            .execute("sue_file", &json!({"action":"drop","name":"A.png"}))
            .unwrap();
        assert_eq!(placed["changed"], true);
        assert!(placed.get("brush_import").is_none());
        assert!(placed.get("pending_review").is_none());
    }

    #[test]
    fn grouped_drop_checks_each_picture_before_opening_a_dialog() {
        use super::drop_names;
        use serde_json::json;
        assert_eq!(
            drop_names(&json!({"files":["cut 9.PNG","横 2.tif","cam.psd"]})).unwrap(),
            ["cut 9.PNG", "横 2.tif", "cam.psd"]
        );
        assert_eq!(
            drop_names(&json!({"name":"brush.suepack"})).unwrap(),
            ["brush.suepack"]
        );
        for invalid in [
            json!({"files":[]}),
            json!({"files":["a.png"]}),
            json!({"files":["a.png","../b.png"]}),
            json!({"name":"a.png","files":["a.jpg","b.png"]}),
            json!({"files":["a.png","b.sue"]}),
            json!({"files":["a.png","b.suepack"]}),
            json!({"files":["a.png",42]}),
            json!({"files":vec!["p.png";4097]}),
            json!({"name":"test.sue"}),
        ] {
            assert!(drop_names(&invalid).is_err());
        }
    }
    #[test]
    fn agent_outputs_are_flat_workspace_files() {
        for unsafe_name in [
            "",
            "..",
            "../a",
            "a\\b",
            "C:art",
            "art:channel",
            "NUL.png",
            "COM1",
            "x.",
        ] {
            assert!(super::filename(unsafe_name).is_err(), "{unsafe_name}");
        }
        assert_eq!(super::filename("潮 01.sue"), Ok("潮 01.sue"));
    }
}
