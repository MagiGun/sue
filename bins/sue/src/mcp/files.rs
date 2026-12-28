//! All native edits target private session files. The client can publish
//! a new file under its workspace, never replace an existing drawing.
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
        "List workspace inputs, open a private copy, drop an image into the current canvas or a .suebrush or .suepack for review with sue_ui, save a new .sue checkpoint, export a new .clip/.psd/.psb with a frame preview and conversion report, import_frames from files in playback order, export_frames as a .zip of full-resolution PNGs with camera motion and output framing (up to 4096 frames, playback range by default), export_sheet or import_sheet (.csv or .xdts), or answer/cancel the pending file picker. CSV frame numbers start at 1. XDTS cel timing and key or breakdown marks use zero-based frame numbers. Review omitted_marks on XDTS export. Import replaces each listed animation folder in full, using existing drawings. Empty entries hold, x clears. Use single filenames. Native Save works in private storage. Use this tool to publish a copy before disconnecting.",
        json!({
            "action":{"enum":["list","open","drop","save","export","import_frames","export_frames","export_sheet","import_sheet","answer","cancel"]},"name":{"type":"string"},
            "x":{"type":"number"},"y":{"type":"number"},
            "frame":{"type":"integer","minimum":0,"description":"Zero-based preview frame on export or first frame on export_frames. Defaults to the playback range start."},
            "last_frame":{"type":"integer","minimum":0,"description":"Inclusive zero-based end of export_frames. Defaults to the playback range end."},
            "paper":{"type":"boolean","description":"Include paper on export_frames. Defaults to true."},
            "crop":{"type":"boolean","description":"Use the animation output rectangle on export_frames. Defaults to true. Use false to retain overflow."},
            "camera":{"type":"boolean","description":"Render 2D camera motion on export_frames. Defaults to true."},
            "fps":{"type":"integer","minimum":1,"maximum":240,"description":"Export frames at 1 to 240 fps or omit to preserve the source rate. Limit 4096 images. With import_frames supply 1 to 120 fps for a new timeline. Defaults to 12 on import."},
            "files":{"type":"array","items":{"type":"string"},"minItems":1,"maxItems":4096,"description":"Workspace filenames for import_frames. Use name as the animation folder name."},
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

impl Session {
    pub(super) fn picker(&self) -> Option<Json> {
        self.runtime.pending_pick().map(|p|json!({
            "title":p.title,"purpose":p.purpose,"save_as":p.save_as,"extensions":p.extensions,"folder":p.folders
        }))
    }

    fn input_copy(&self, name: &str) -> Result<PathBuf, String> {
        let path = self.workspace.join(filename(name)?);
        let metadata = fs::symlink_metadata(&path).map_err(err)?;
        if !metadata.is_file()
            || !fs::canonicalize(&path)
                .map_err(err)?
                .starts_with(&self.workspace)
            || metadata.len() > 512 * 1024 * 1024
        {
            return Err("Use a regular workspace file up to 512 MiB.".into());
        }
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
    fn file(&mut self, a: &Json) -> Answer {
        let action = a["action"].as_str().unwrap_or_default();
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
                return self.publish_staged(name, &staged);
            }
            return self.state(&json!({}));
        }
        match action {
            "export_frames" => self.export_frames(a, name),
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
            "drop" => {
                if name.to_ascii_lowercase().ends_with(".sue") {
                    return Err("Open projects in a fresh session.".into());
                }
                self.picture()?;
                let target = self.input_copy(name)?;
                let review = self.drop_on_canvas(target, a)?;
                let mut state = self.state(&json!({}))?;
                if review {
                    state["pending_review"] = true.into();
                }
                Ok(state)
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

#[cfg(test)]
mod tests {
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
