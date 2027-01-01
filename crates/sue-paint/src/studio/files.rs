//! Opening, importing, saving, exporting and printing pictures.

pub(crate) mod aseprite;
mod clip_review;
mod comic;
pub(crate) mod openexr;
mod photo;
mod photoshop;
mod replace;
pub(super) mod review;
mod scan;
mod world_drop;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sue_core::txn::{Batch, SpawnEntity};
use sue_core::{CHILD, Entity, EntityId, RasterTile2D, Relation};
use sue_model::class;
use sue_model::picture;
use sue_platform::write_atomic;
use sue_wm::export::{ExportDialog, ExportPage, PictureSettings, SoundSettings};
use sue_wm::job_list::{JobList, JobListRequest};
use sue_wm::ui::Answer;
use sue_wm::{AppletContext, AppletId, FilePick, FileType, ShellRequest};

use super::{
    BRUSHES, CanvasImport, FONTS, ID, OPENS, SuePaint, canvas_import, has_extension, me_id, opens,
};
use crate::composite::{self, RenderOptions};
use crate::doc;
pub(super) use world_drop::Landing;

/// What File's exports keep between one export and the next, and the
/// dialogs they show: the export settings dialog, Batch Convert
/// Pictures, and the file each canvas was last written to (File, Show
/// in Folder).
#[derive(Debug, Default)]
pub(crate) struct Files {
    /// Last Clip Studio file loaded or written successfully for each canvas.
    pub(super) clip_stamps: HashMap<EntityId, (PathBuf, sue_platform::fs::project::Stamp)>,
    /// Closing a changed canvas pauses here until Save or an explicit discard.
    pub(super) close_question: Option<EntityId>,
    /// Positions and display versions of the snapshot being written.
    pub(super) project_marks: HashMap<EntityId, super::saving::ProjectMark>,
    /// An exact File, Revert waiting for its first redraw.
    pub(super) reverted: Option<(EntityId, u64)>,
    /// An encoded .clip waiting for a decision about conversion losses.
    clip_review: Option<clip_review::Review>,
    comic: Option<comic::Loading>,
    /// File, Import, Scan while the scanner's dialog is open.
    scan: scan::Scanning,
    /// The file being read goes away again: a canvas made of it has no
    /// file to be saved to.
    loose: bool,
    import_details: bool,
    issues_only: bool,
    /// File > Import Report. Does not enqueue announcements or open windows.
    pub(super) review: review::Review,
    /// The canvas and revision that asked for a duplicate's destination.
    clip_pick: Option<(EntityId, u64)>,
    photoshop_pick: Option<(EntityId, u64, bool)>,
    photoshop_review: Option<photoshop::Review>,
    /// How OpenEXR files are read, once that has been asked.
    pub(super) exr: Option<openexr::Reading>,
    /// The export settings dialog while it is open.
    pub(crate) export: Option<ExportDialog>,
    /// The view of an endless canvas whose file is being picked.
    pub(crate) view_export: Option<sue_picture::endless::view::Frame>,
    /// The Zoom Movie whose file is being picked.
    pub(crate) zoom_movie: Option<crate::canvas::endless::movie::Flight>,
    /// The picture page as the last export left it, so the next one
    /// starts there (this run).
    picture: Option<PictureSettings>,
    /// The sound page as the last audio export left it.
    sound: Option<SoundSettings>,
    /// Batch Convert Pictures' list, kept while a run goes on after its
    /// dialog closed.
    pub(crate) batch: Option<JobList>,
    /// Batch Convert Pictures' dialog shows.
    pub(crate) batch_open: bool,
    /// The file each canvas was last opened from or written to.
    pub(super) written: HashMap<EntityId, PathBuf>,
}

impl Files {
    /// `true` while one of these dialogs is open, so it owns the keys.
    pub(crate) fn dialog_open(&self) -> bool {
        self.close_question.is_some()
            || self.export.is_some()
            || self.batch_open
            || self.clip_review.is_some()
            || self.photoshop_review.is_some()
            || self.comic.is_some()
            || self.import_details
    }

    /// Closes the dialogs (a run of the batch list goes on).
    pub(crate) fn close(&mut self) {
        self.close_question = None;
        self.comic = None;
        self.import_details = false;
        self.clip_review = None;
        self.clip_pick = None;
        self.photoshop_pick = None;
        self.photoshop_review = None;
        self.export = None;
        self.batch_open = false;
    }
}

/// The extensions Batch Convert Pictures takes: the pictures Sue Paint
/// opens that are flat.
fn batch_extensions() -> Vec<&'static str> {
    OPENS
        .iter()
        .copied()
        .filter(|extension| sue_io::picture_ops::reads(Path::new(&format!("a.{extension}"))))
        .collect()
}

// An agent can answer a pending picker even though it has no desktop.
pub(crate) fn ask_export_destination(cx: &AppletContext<'_>) -> bool {
    cx.view.interactive || sue_platform::is_agent_session()
}

pub(crate) fn canvas_export_name(arena: &sue_core::Arena, picture: EntityId) -> String {
    let Ok(entity) = arena.get_by_id(picture) else {
        return tr!("picture");
    };
    if sue_platform::is_agent_session() {
        // Batch export also uses this label to build a path beside the
        // chosen file. Keep separators and drive prefixes out of it.
        entity.name().replace(['/', '\\', ':'], "_")
    } else {
        entity.name().to_owned()
    }
}

impl SuePaint {
    /// File, Save Duplicate and Export (Single Layer) as `ext`: the
    /// export settings dialog, for the canvas flattened, with `ext`
    /// chosen and the rest as the last export left it. Export writes it.
    pub(crate) fn export(&mut self, cx: &mut AppletContext<'_>, ext: &str) {
        if self.endless_export(cx) {
            return;
        }
        let Some(picture) = self.picture() else {
            return;
        };
        let size = cx
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(picture::size)
            .map(|[width, height]| (width, height));
        let mut settings = self
            .files
            .picture
            .clone()
            .unwrap_or_else(|| PictureSettings::from_rice(cx.rice()));
        if !settings.choose_format(ext) {
            cx.fail(tr!("export-failed", error = ext));
            return;
        }
        let mut dialog = ExportDialog::for_picture(tr!("export-settings"), settings, size);
        dialog.world = crate::exr::has_world(&cx.world.arena, picture);
        dialog.cmyk = self
            .proof_settings
            .in_cmyk()
            .then(|| tr!("press-tiff-note", name = self.proof_settings.name()));
        self.files.export = Some(dialog);
    }

    /// File, Export Animation, Audio: the sound page of the export
    /// settings dialog, for the timeline's sound mixed.
    pub(crate) fn export_audio(&mut self, cx: &mut AppletContext<'_>) {
        if !self.has_sound(&cx.world.arena) {
            cx.fail(tr!("no-sound-on-the-timeline"));
            return;
        }
        let settings = self.files.sound.clone().unwrap_or_default();
        self.files.export = Some(ExportDialog::for_sound(tr!("export-audio"), settings));
    }

    /// `true` when the timeline of the canvas in front has an audio clip
    /// on a track that plays.
    pub(crate) fn has_sound(&self, arena: &sue_core::Arena) -> bool {
        self.picture()
            .and_then(|picture| crate::anim::timeline(arena, picture))
            .is_some_and(|sequence| {
                crate::anim::audio_tracks(sequence)
                    .into_iter()
                    .any(|index| {
                        let track = &sequence.tracks[index];
                        !track.muted && !track.clips().is_empty()
                    })
            })
    }

    /// Writes what the export settings dialog was accepted with.
    fn exported(&mut self, cx: &mut AppletContext<'_>, dialog: &ExportDialog) {
        let written = match dialog.page {
            ExportPage::Picture => {
                self.files.picture = Some(dialog.picture.clone());
                let Some(picture) = self.picture() else {
                    return;
                };
                if dialog.extension() == "exr" {
                    let export = crate::exr::Export {
                        frame: self.export_frame(&cx.world.arena, picture),
                        layers: dialog.picture.layers,
                        world: dialog.picture.world,
                        ..Default::default()
                    };
                    crate::exr::encode(&cx.world.arena, picture, &export)
                } else {
                    let options = RenderOptions {
                        paper: true,
                        drafts: false,
                    };
                    let Some(flat) = self.flatten_picture_export(&cx.world.arena, picture, options)
                    else {
                        cx.fail(tr!("this-picture-has-no-size"));
                        return;
                    };
                    let press = self.proof_settings.for_press(&cx.world.arena, picture);
                    dialog.picture.export(&flat, press.as_ref())
                }
            }
            ExportPage::Sound => {
                self.files.sound = Some(dialog.sound.clone());
                let Some(pcm) = self
                    .timeline_here(&cx.world.arena)
                    .and_then(|(_, sequence, _)| crate::anim::mix(&cx.world.arena, &sequence))
                else {
                    cx.fail(tr!("no-sound-on-the-timeline"));
                    return;
                };
                dialog.sound.export(&pcm)
            }
        };
        match written {
            Ok(bytes) => self.export_bytes(cx, bytes, dialog.extension()),
            Err(error) => cx.fail(tr!(
                "export-failed",
                error = sue_lang::translate("io", &error)
            )),
        }
    }

    /// File, Batch Convert Pictures: its dialog, with the list as it was
    /// left (a run may still be going).
    pub(crate) fn batch_convert(&mut self, cx: &AppletContext<'_>) {
        let actions = self.auto.picture_actions(self.main, self.sub);
        self.files
            .batch
            .get_or_insert_with(|| JobList::from_rice(cx.rice()))
            .offer(actions);
        self.files.batch_open = true;
    }

    /// Takes in the batch list's finished conversions; when a run ends,
    /// says how it went and shows the first result in the file manager
    /// if the list asks for that.
    pub(crate) fn poll_batch(&mut self, cx: &mut AppletContext<'_>) {
        let Some(list) = self.files.batch.as_mut() else {
            return;
        };
        let Some(summary) = list.poll() else {
            return;
        };
        let reveal = list.reveal_after;
        if summary.done.is_empty() {
            cx.fail(summary.message());
        } else {
            cx.notify(summary.message());
            if reveal {
                reveal_file(cx, &summary.done[0]);
            }
        }
    }

    /// File, Show in Folder: the file the canvas in front was last opened
    /// from or written to, shown in the file manager.
    pub(crate) fn show_in_folder(&mut self, cx: &mut AppletContext<'_>) {
        match self.file_of_canvas() {
            Some(path) => reveal_file(cx, &path),
            None => cx.fail(tr!("canvas-has-no-file-yet")),
        }
    }

    /// The file the canvas in front was last opened from or written to:
    /// what Show in Folder shows.
    pub(crate) fn file_of_canvas(&self) -> Option<PathBuf> {
        let picture = self.picture()?;
        self.files
            .written
            .get(&picture)
            .map(PathBuf::as_path)
            .or_else(|| {
                self.save_targets
                    .get(&picture)
                    .map(super::saving::SaveTarget::path)
            })
            .or_else(|| self.clip_paths.get(&picture).map(PathBuf::as_path))
            .map(Path::to_path_buf)
    }

    /// The export settings dialog and Batch Convert Pictures, over the
    /// studio, for one frame.
    pub(super) fn files_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &sue_wm::Theme,
    ) {
        // The tick polls too, while Sue Paint is not shown.
        self.poll_batch(cx);
        if self.photoshop_review_ui(ctx, cx, theme) {
            return;
        }
        if let Some(mut dialog) = self.files.export.take() {
            match dialog.show(ctx, theme) {
                Some(Answer::Accept) => self.exported(cx, &dialog),
                Some(_) => match dialog.page {
                    // What was set is kept for the next export.
                    ExportPage::Picture => self.files.picture = Some(dialog.picture),
                    ExportPage::Sound => self.files.sound = Some(dialog.sound),
                },
                None => self.files.export = Some(dialog),
            }
        }
        if !self.files.batch_open {
            return;
        }
        let Some(list) = self.files.batch.as_mut() else {
            self.files.batch_open = false;
            return;
        };
        let (answer, requests) = list.show_dialog(ctx, theme, &tr!("batch-convert-pictures"));
        if answer == Some(Answer::Cancel) {
            self.files.batch_open = false;
        }
        let start = Some(self.last_dir.clone().unwrap_or_else(|| export_dir(cx)));
        for request in requests {
            match request {
                JobListRequest::AddFiles => cx.request(ShellRequest::PickFile(
                    FilePick::open(Some(me_id()), "batch-add", &tr!("batch-convert-pictures"))
                        .extensions(&batch_extensions())
                        .starting_in(start.clone()),
                )),
                JobListRequest::AddFolder => cx.request(ShellRequest::PickFile(
                    FilePick::open(Some(me_id()), "batch-add", &tr!("batch-convert-pictures"))
                        .folder()
                        .starting_in(start.clone()),
                )),
                JobListRequest::ChooseFolder => cx.request(ShellRequest::PickFile(
                    FilePick::open(
                        Some(me_id()),
                        "batch-output",
                        &tr!("batch-convert-pictures"),
                    )
                    .folder()
                    .starting_in(start.clone()),
                )),
                JobListRequest::Reveal(path) => reveal_file(cx, &path),
            }
        }
    }

    /// A file or folder the system's dialog chose for Batch Convert
    /// Pictures: `batch-add` puts it on the list, `batch-output` makes
    /// it where results go. Returns `false` for other picks.
    pub(super) fn batch_picked(
        &mut self,
        cx: &mut AppletContext<'_>,
        purpose: &str,
        path: &Path,
    ) -> bool {
        let Some(list) = self.files.batch.as_mut() else {
            return false;
        };
        match purpose {
            "batch-add" => {
                if list.add_path(path) == 0 {
                    cx.notify(tr!("no-pictures-in-folder"));
                }
            }
            "batch-output" => list.set_folder(path),
            _ => return false,
        }
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        true
    }

    /// Asks where to write the exported `bytes` (`ext` files), or writes
    /// them to the exports folder when nobody is there to ask.
    pub(crate) fn export_bytes(&mut self, cx: &mut AppletContext<'_>, bytes: Vec<u8>, ext: &str) {
        let Some(picture) = self.picture() else {
            return;
        };
        let name = canvas_export_name(&cx.world.arena, picture);
        let file = format!("{name}.{ext}");
        // File pickers filter on the last suffix, including for .item.zip.
        let ext = ext.rsplit('.').next().unwrap_or(ext);
        if ask_export_destination(cx) {
            // The save dialog asks where; `picked` writes it.
            let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
            self.pending_export = Some(bytes);
            cx.request(ShellRequest::PickFile(
                FilePick::save(
                    Some(AppletId::new(ID).expect("a valid id")),
                    "export",
                    &tr!("export"),
                    &file,
                )
                .extensions(&[ext])
                .starting_in(Some(start)),
            ));
        } else {
            let path = free_path(&export_dir(cx).join(&file));
            self.write_export(cx, &path, &bytes, false);
        }
    }

    /// Save As: the save dialog asks where and as what, a Sue project or
    /// any picture format (the picture flattened, as Export does).
    pub(crate) fn save_as(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            cx.request(ShellRequest::Command("file.save_as".to_owned()));
            return;
        };
        // Lines at every zoom fit in no picture format: a project it is.
        if !cx.view.interactive || self.endless(&cx.world.arena) {
            cx.request(ShellRequest::Command("file.save_as".to_owned()));
            return;
        }
        let name = cx
            .world
            .arena
            .get_by_id(picture)
            .map_or_else(|_| tr!("picture"), |entity| entity.name().to_owned());
        let saves_clip = crate::clip_io::saves_clip(cx);
        let mut types = save_as_types(saves_clip);
        let mut extension = if saves_clip { "clip" } else { "sue" };
        // A canvas of an Aseprite file is offered as one again.
        if matches!(
            self.save_targets.get(&picture),
            Some(super::saving::SaveTarget::Sprite { .. })
        ) && let Some(at) = types.iter().position(aseprite::is_type)
        {
            types[..=at].rotate_right(1);
            extension = "aseprite";
        }
        let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(me_id()),
                "save-as",
                &tr!("save-as"),
                &format!("{name}.{extension}"),
            )
            .for_document(picture)
            .types(types)
            .starting_in(Some(start)),
        ));
    }

    /// Writes what Save As picked: the project, or the flattened picture in
    /// the format of `path`'s extension.
    pub(super) fn save_as_to(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let extension = path
            .extension()
            .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(extension.as_str(), "" | "sue") && self.endless(&cx.world.arena) {
            fail_save(cx, &tr!("endless-saves-sue"));
            return;
        }
        if extension == "clip" {
            if let Some(picture) = self.picture() {
                self.write_clip(cx, picture, path);
            }
            return;
        }
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        if extension == "sue" || extension.is_empty() {
            let path = if extension.is_empty() {
                path.with_extension("sue")
            } else {
                path.to_path_buf()
            };
            // The project is the shell's to write.
            let mut pick = FilePick::save(None, "save-project", &tr!("save-project"), "");
            pick.project_document = self.picture();
            cx.request(ShellRequest::Picked { pick, path });
            return;
        }
        let Some(picture) = self.picture() else {
            return;
        };
        if matches!(extension.as_str(), "psd" | "psb") {
            self.photoshop_copy(cx, picture, path, true);
            return;
        }
        if matches!(extension.as_str(), "aseprite" | "ase") {
            self.write_ase(cx, picture, path, "");
            return;
        }
        let options = RenderOptions {
            paper: true,
            drafts: false,
        };
        let Some(flat) = self.flatten_picture_export(&cx.world.arena, picture, options) else {
            cx.fail(tr!("this-picture-has-no-size"));
            return;
        };
        let press = self.proof_settings.for_press(&cx.world.arena, picture);
        let quality = jpeg_quality(cx);
        match sue_io::encode_for(
            &flat,
            &extension,
            quality,
            super::JXL_EFFORT,
            press.as_ref(),
        ) {
            Ok(bytes) => {
                if self.write_export(cx, path, &bytes, true) {
                    cx.request(ShellRequest::Remember {
                        path: path.to_path_buf(),
                        saved: true,
                    });
                }
            }
            Err(error) => fail_save(
                cx,
                &tr!(
                    "cannot-save-as",
                    extension = extension,
                    error = crate::why(&error)
                ),
            ),
        }
    }

    /// Writes an encoded export to `path` and says where it went. Returns
    /// `true` once written. When it is a save (`saving`) and fails, the
    /// notice says the canvas is still open and offers Save As....
    pub(crate) fn write_export(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        bytes: &[u8],
        saving: bool,
    ) -> bool {
        let result = write_atomic(path, bytes);
        if result.is_ok() {
            self.keep_inks_of(path, bytes);
        }
        self.export_result(cx, path, bytes.len(), saving, result)
    }

    /// The same notices and Show in Folder for new copies and replacements.
    fn export_result(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        length: usize,
        saving: bool,
        result: std::io::Result<()>,
    ) -> bool {
        match result {
            Ok(()) => {
                if let Some(dir) = path.parent() {
                    self.last_dir = Some(dir.to_path_buf());
                }
                if let Some(picture) = self.picture() {
                    self.files.written.insert(picture, path.to_path_buf());
                }
                cx.saved(path, tr!("kib", value = length.div_ceil(1024)));
                true
            }
            Err(error) => {
                let text = tr!(
                    "cannot-write",
                    path = path.display(),
                    error = crate::why(&error)
                );
                if saving {
                    fail_save(cx, &text);
                } else {
                    cx.fail(text);
                }
                false
            }
        }
    }

    /// Asks for a picture file and opens it as a new canvas, or as a new
    /// layer of the current one.
    pub(crate) fn pick_image(&mut self, cx: &mut AppletContext<'_>, as_layer: bool) {
        self.image_dialog(cx, as_layer, false);
    }

    /// Place an image as a new layer with the full source resolution.
    pub(crate) fn image_dialog(&mut self, cx: &mut AppletContext<'_>, as_layer: bool, place: bool) {
        let start = self
            .last_dir
            .clone()
            .or_else(|| cx.catalog.folders.get("home").cloned());
        let (purpose, title) = if place {
            ("place-image", tr!("place-image"))
        } else if as_layer {
            ("layer", tr!("import-picture-as-a-layer"))
        } else {
            ("open", tr!("open-picture-project"))
        };
        cx.request(ShellRequest::PickFile(
            FilePick::open(
                Some(AppletId::new(ID).expect("a valid id")),
                purpose,
                &title,
            )
            .types(if purpose == "open" {
                let mut all = vec!["sue", "cmc"];
                all.extend_from_slice(OPENS);
                vec![
                    FileType::new(&title, &all),
                    FileType::new(&tr!("open-native-project"), &["sue"]),
                    FileType::new(&tr!("open-comic-index"), &["cmc"]),
                    FileType::new(&tr!("open-picture"), OPENS),
                ]
            } else {
                vec![FileType::new(&title, OPENS)]
            })
            .starting_in(start)
            // Several pictures can be chosen at once.
            .many(),
        ));
    }

    /// Opens the picture file at `path` as a new canvas, or as a new layer.
    /// Batch import: each picture in `dir`, by name, as a layer on a page
    /// of its own, the first on the page open now and the rest on new
    /// pages after it.
    pub(super) fn batch_import(&mut self, cx: &mut AppletContext<'_>, dir: &Path) {
        if self.picture().is_none() {
            cx.notify(tr!("open-a-page-first"));
            return;
        }
        let mut files: Vec<PathBuf> = sue_platform::fs::list_dir(dir, false)
            .map(|entries| {
                entries
                    .into_iter()
                    .filter(|entry| !entry.is_dir && opens(&entry.path))
                    .map(|entry| entry.path)
                    .collect()
            })
            .unwrap_or_default();
        files.sort_by_key(|path| path.file_name().map(|name| name.to_ascii_lowercase()));
        if files.is_empty() {
            cx.notify(tr!("no-pictures-in-folder"));
            return;
        }
        let count = files.len();
        for (index, file) in files.iter().enumerate() {
            if index > 0 {
                self.run("story.add", cx);
            }
            self.open_picked(cx, file, true);
        }
        self.last_dir = Some(dir.to_path_buf());
        cx.notify(tr!("batch-imported", count = count));
    }

    /// Route a file handed to the studio using the same importers as
    /// the menus. An action set is imported, never played by a drop.
    pub(super) fn take_file(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if has_extension(path, &[crate::materials::pack::EXTENSION]) {
            self.review_material_pack(cx, path);
            return;
        }
        if has_extension(path, BRUSHES) {
            self.import_brushes(cx, path);
            return;
        }
        if has_extension(path, FONTS) {
            self.add_fonts(cx, &[path.to_path_buf()]);
            return;
        }
        if has_extension(path, crate::colorsets::PALETTES) {
            match sue_platform::fs::read(path) {
                Ok(bytes) => self.open_palette(cx, path, &bytes),
                Err(error) => cx.fail(tr!("cannot-read-it", error = crate::why(&error))),
            }
            return;
        }
        let import = canvas_import(path);
        if matches!(
            import,
            Some(
                CanvasImport::Model
                    | CanvasImport::Vector
                    | CanvasImport::Movie
                    | CanvasImport::Audio
            )
        ) && self.endless_refuses(cx)
        {
            return;
        }
        match import {
            Some(CanvasImport::Model) => self.import_3d(cx, path),
            Some(CanvasImport::Vector) => self.import_file(cx, "import-vector", path),
            Some(CanvasImport::Movie) if self.picture().is_none() => self.new_from_movie(path, cx),
            Some(CanvasImport::Movie) => self.import_file(cx, "import-movie", path),
            Some(CanvasImport::Actions) => {
                self.auto_picked("auto-import", path, cx);
            }
            Some(CanvasImport::Audio) => {
                let timeline = self
                    .picture()
                    .and_then(|picture| crate::anim::timeline(&cx.world.arena, picture))
                    .is_some();
                if timeline {
                    self.import_audio(cx, path);
                } else {
                    cx.fail(tr!("make-timeline-first-animation-timeline-new"));
                }
            }
            None => self.open_picked(cx, path, false),
        }
    }

    /// Adds font files to Sue and shows the last one in Manage Fonts.
    pub(super) fn add_fonts(&mut self, cx: &mut AppletContext<'_>, files: &[PathBuf]) {
        let mut added = None;
        for file in files {
            let made = sue_platform::fs::read(file)
                .map_err(sue_wm::fonts::AddError::Write)
                .and_then(|bytes| sue_wm::fonts::add(file, &bytes));
            match made {
                Ok(family) => added = Some(family),
                Err(error) => cx.fail(tr!(
                    "cannot-add-font",
                    file = file.file_name().unwrap_or_default().to_string_lossy(),
                    error = error
                )),
            }
        }
        if let Some(family) = added {
            self.dialog = Some(crate::dialogs::Dialog::Fonts(
                sue_wm::fonts::FontManager::at(family),
            ));
        }
    }

    pub(crate) fn open_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path, as_layer: bool) {
        self.open_picked_at(cx, path, as_layer, None);
    }

    /// A placement keeps the image's pixels intact. Its position belongs
    /// to the same transaction as the new layer, including on redo.
    pub(crate) fn open_picked_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        as_layer: bool,
        at: Option<egui::Pos2>,
    ) {
        self.open_at(cx, path, as_layer, at.map(Landing::Flat));
    }

    fn open_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        as_layer: bool,
        at: Option<Landing>,
    ) {
        if as_layer && self.endless_refuses(cx) {
            return;
        }
        if let Some(bytes) = sue_platform::fs::image_drop::bytes(path) {
            return self.open_read(cx, path, &bytes, as_layer, at);
        }
        if has_extension(path, &["clip"]) {
            // Begin indexing fonts before decoding the layer tree.
            let _ = sue_wm::fonts::ready();
        }
        if has_extension(path, &["cmc"]) {
            if as_layer {
                cx.fail(tr!("open-comic-layer"));
            } else {
                self.start_comic(cx, vec![path.to_path_buf()]);
            }
            return;
        }
        if has_extension(path, &["sue"]) {
            if as_layer {
                cx.fail(tr!("project-is-not-layer"));
            } else {
                cx.request(ShellRequest::OpenFile(path.to_path_buf()));
            }
            return;
        }
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        if self.picture().is_some() && has_extension(path, &crate::model3d::EXTENSIONS) {
            if !matches!(at, Some(Landing::World(..)))
                && !self.layer_import_editable(&cx.world.arena, 1)
            {
                return cx.fail(tr!("timeline-import-locked"));
            }
            self.import_3d_at(cx, path, at);
            return;
        }
        match sue_platform::fs::read(path) {
            Ok(bytes) => self.open_read(cx, path, &bytes, as_layer, at),
            Err(error) => cx.fail(tr!(
                "cannot-read",
                path = path.display(),
                error = crate::why(&error)
            )),
        }
    }

    /// Opens `bytes`, read from `path`. A canvas made of a real file knows
    /// it, and Recent lists it.
    fn open_read(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        bytes: &[u8],
        as_layer: bool,
        at: Option<Landing>,
    ) {
        let before = self.picture();
        if let Err(error) = self.open_bytes_at(cx, path, bytes, as_layer, at) {
            return cx.fail(error);
        }
        if as_layer || sue_platform::fs::image_drop::bytes(path).is_some() {
            return;
        }
        // An OpenEXR file may still wait for its exposure.
        if let Some(picture) = self.picture().filter(|id| Some(*id) != before) {
            self.files.written.insert(picture, path.to_path_buf());
            Self::remember_recent(cx, path);
        }
    }

    /// Opens picture file `bytes` (read from `path`) as a new canvas or as a
    /// new layer. A single-file model goes on the current canvas.
    ///
    /// # Errors
    /// If the file cannot be decoded as a picture or model.
    pub fn open_bytes(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        bytes: &[u8],
        as_layer: bool,
    ) -> Result<(), String> {
        self.open_bytes_at(cx, path, bytes, as_layer, None)
    }

    fn open_bytes_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        bytes: &[u8],
        as_layer: bool,
        at: Option<Landing>,
    ) -> Result<(), String> {
        if as_layer {
            return self.read_in(cx, path, bytes, true, at);
        }
        self.start_work(cx, |paint, cx| paint.read_in(cx, path, bytes, false, at))
    }

    fn read_in(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        bytes: &[u8],
        as_layer: bool,
        at: Option<Landing>,
    ) -> Result<(), String> {
        if as_layer
            && !matches!(at, Some(Landing::World(..)))
            // Layered Photoshop import lands beside the current layer.
            // Check its actual destination and layer count in open_layers.
            && (at.is_some() || !(bytes.starts_with(b"8BPS") || aseprite::is(bytes)))
            && !self.layer_import_editable(&cx.world.arena, 1)
        {
            return Err(tr!("timeline-import-locked"));
        }
        let name = path.file_stem().map_or_else(
            || tr!("picture"),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let file = path
            .file_name()
            .map_or_else(String::new, |file| file.to_string_lossy().into_owned());
        // Virtual drops have no directory to resolve sidecars against.
        // Some providers supply a generic name for a self-contained GLB.
        if self.picture().is_some()
            && (has_extension(path, &crate::model3d::EXTENSIONS)
                || (as_layer && bytes.starts_with(b"glTF")))
        {
            let extension = if bytes.starts_with(b"glTF") && !has_extension(path, &["vrm"]) {
                "glb"
            } else {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .unwrap_or_default()
            };
            let model = crate::model3d::import(bytes.to_vec(), &name, extension, &|_| None)
                .map_err(|error| tr!("cannot-import", name = name, error = crate::why(&error)))?;
            self.place_model(cx, &name, model, at)?;
            return Ok(());
        }
        // Adobe's swatch files share the ending of an Aseprite file.
        if bytes.starts_with(b"ASEF") {
            self.open_palette(cx, path, bytes);
            return Ok(());
        }
        if sue_io::openexr::is_exr(bytes) {
            if self.waits_for_exposure(path, &file, bytes, as_layer, at)? {
                return Ok(());
            }
            let one = at.is_some() || self.files.exr.is_some_and(|reading| reading.flat);
            if !(one && as_layer && self.picture().is_some()) {
                return self.open_exr(cx, path, &name, &file, bytes, as_layer);
            }
        }
        let sprite = aseprite::is(bytes);
        let layered = bytes.starts_with(b"8BPS") || sprite || sue_io::clip::sniff(bytes);
        let place = layered && as_layer && at.is_some() && self.picture().is_some();
        if layered && !place {
            // A multi-layer drop must update the insertion point too.
            // Otherwise the next file lands underneath this one and a
            // lingering mask/selection can target the previous layer.
            let prior = self.picture().filter(|_| as_layer).map(|picture| {
                let layers: std::collections::HashSet<_> = doc::layers(&cx.world.arena, picture)
                    .iter()
                    .map(|info| info.id)
                    .collect();
                (picture, layers)
            });
            if bytes.starts_with(b"8BPS") {
                self.open_psd(cx, &name, &file, bytes, as_layer)?;
            } else if sprite {
                self.open_ase(cx, path, &name, bytes, as_layer)?;
            } else {
                self.open_clip(cx, path, &name, &file, bytes, as_layer)?;
            }
            if let Some((picture, known)) = prior
                && let Some(id) = doc::layers(&cx.world.arena, picture)
                    .iter()
                    .rev()
                    .find(|info| !known.contains(&info.id))
                    .map(|info| info.id)
                && let Some(doc) = self.doc_mut()
            {
                doc.layer = Some(id);
                doc.picked.clear();
                doc.mask_edit = false;
                if at.is_some() {
                    doc.set_selection(None);
                }
            }
            return Ok(());
        }
        let photo::Photo {
            format,
            rgba,
            mut metadata,
        } = if place {
            let mut metadata = sue_io::PhotoInfo::default();
            let rgba = if sprite {
                sue_io::ase::read(bytes)
                    .and_then(|ase| {
                        aseprite::flat(&ase, &name).ok_or_else(|| tr!("comic-cannot-place"))
                    })
                    .map_err(|error| tr!("cannot-open", file = file, error = crate::why(&error)))?
            } else if bytes.starts_with(b"8BPS") {
                let (source, features) = sue_io::psd::decode_psd_with_features(bytes)
                    .map_err(|error| tr!("cannot-open", file = file, error = crate::why(&error)))?;
                metadata.icc_ignored = features.profile_ignored;
                metadata.inks = source.inks;
                metadata.dpi = sue_io::psd::psd_info(bytes).ok().and_then(|info| info.dpi);
                RasterTile2D::from_bytes(
                    source.width,
                    source.height,
                    sue_core::PixelFormat::Rgba8,
                    source.merged,
                )
                .map_err(|e| {
                    tr!(
                        "cannot-open",
                        file = file,
                        error = crate::why(&e.to_string())
                    )
                })?
            } else {
                let (arena, id) = crate::clip_io::picture_arena(bytes)
                    .ok_or_else(|| tr!("comic-cannot-place"))?;
                composite::flatten(
                    &arena,
                    id,
                    RenderOptions {
                        paper: true,
                        drafts: false,
                    },
                )
                .ok_or_else(|| tr!("comic-cannot-place"))?
            };
            photo::Photo {
                format: rgba.format(),
                rgba,
                metadata,
            }
        } else {
            let exposure = self.files.exr.map_or(0.0, |reading| reading.exposure);
            photo::read(path, &file, bytes, exposure)?
        };

        let ignored = metadata.icc_ignored;
        let inks = metadata.inks.take();
        let exact = inks.as_ref().map_or(&[][..], |inks| &inks.exact);
        let target = self.picture().filter(|_| as_layer);
        match (target, at) {
            (Some(picture), Some(Landing::World(world, point))) => {
                let rgba = crate::depth::fitting(&cx.world.arena, picture, rgba);
                let mut layer = Entity::new(name, rgba).with_class(class::LAYER);
                metadata.attach(&mut layer);
                if self.drop_drawing(cx, picture, world, layer, point)? {
                    self.files.review.placed(picture, &file, place, ignored);
                    if place {
                        cx.notify(tr!("comic-placed"));
                    }
                }
            }
            (Some(picture), _) => {
                let size = [rgba.width(), rgba.height()];
                let mut layer = Entity::new(name, rgba).with_class(class::LAYER);
                // Source print size belongs to the imported photo. Placing
                // it must not alter the destination canvas resolution.
                metadata.attach(&mut layer);
                if let Some(Landing::Flat(at)) = at
                    && let Some(page) = cx
                        .world
                        .arena
                        .get_by_id(picture)
                        .ok()
                        .and_then(picture::size)
                {
                    let offset = Self::image_offset(at, page, size);
                    for (key, value) in [picture::X, picture::Y].into_iter().zip(offset) {
                        if value != 0 {
                            layer = layer.with_property(key, value);
                        }
                    }
                }
                let id = layer.id();
                let spawn = doc::landed(&cx.world.arena, picture, self.layer(), layer);
                let label = sue_core::ReversibleTransaction::label(&spawn);
                let mut edit = Batch::new(label).then(spawn);
                if let Some(add) = crate::inks::add(&cx.world.arena, picture, exact) {
                    edit = edit.then(add);
                }
                if Self::apply(cx, edit) {
                    self.files.review.placed(picture, &file, place, ignored);
                    if let Some(doc) = self.doc_mut() {
                        doc.layer = Some(id);
                        doc.picked.clear();
                        doc.mask_edit = false;
                        if at.is_some() {
                            doc.set_selection(None);
                        }
                    }
                    if at.is_some() {
                        self.show_placed(picture, id);
                        if place {
                            cx.notify(tr!("comic-placed"));
                        }
                    }
                }
            }
            (None, _) => {
                let (width, height) = (rgba.width(), rgba.height());
                let virtual_image =
                    self.files.loose || sue_platform::fs::image_drop::bytes(path).is_some();
                let mut image = Entity::empty(name.clone(), class::IMAGE)
                    .with_property(picture::WIDTH, i64::from(width))
                    .with_property(picture::HEIGHT, i64::from(height))
                    .with_meta(sue_io::meta::BYTES, bytes.len().to_string());
                let deep = rgba.is_deep();
                if deep {
                    image = image.with_property(picture::DEPTH, 16_i64);
                }
                if !exact.is_empty() {
                    image = image.with_property(crate::inks::EXACT_INKS, crate::inks::value(exact));
                }
                if !virtual_image {
                    image.set_meta(sue_io::meta::SOURCE, path.display().to_string());
                }
                sue_io::PhotoInfo {
                    dpi: Some(metadata.dpi.unwrap_or(72.0)),
                    ..metadata
                }
                .attach(&mut image);
                let picture_id = image.id();
                let layer = Entity::new(name.clone(), rgba).with_class(class::LAYER);
                let layer_id = layer.id();
                let edit = Batch::new(tr!("open-3", file = file))
                    .then(SpawnEntity::new(image))
                    .then(
                        SpawnEntity::new(layer).with_relation(
                            Relation::new(picture_id, CHILD, layer_id)
                                .ordered(sue_core::OrderKey::default()),
                        ),
                    );
                if Self::apply(cx, edit) {
                    self.activate(&cx.world.arena, picture_id);
                    if virtual_image {
                        // This new canvas has no backing file. The first
                        // composite must not establish a clean version.
                        self.clean.insert(picture_id, u64::MAX);
                    } else {
                        self.saved_at.insert(picture_id, cx.history.cursor());
                        self.stroke_marks.saved_now(picture_id, cx.arena());
                    }
                    if !virtual_image && super::saving::writes_back(path, bytes, format, deep) {
                        self.opened_from(
                            picture_id,
                            super::saving::SaveTarget::Picture {
                                path: path.to_path_buf(),
                                merge_ok: false,
                            },
                        );
                    }
                }
            }
        }
        if ignored {
            cx.notify(tr!("photo-profile-ignored", file = file));
        }
        if let Some(inks) = &inks {
            self.load_press_of(cx, &file, inks);
        }
        Ok(())
    }

    /// Opens a Clip Studio file as a new canvas with its layers, or into
    /// the current canvas. File > Import Report retains conversion details
    /// even when the destination already has its own report.
    pub(super) fn open_clip(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        name: &str,
        file: &str,
        bytes: &[u8],
        as_layer: bool,
    ) -> Result<(), String> {
        let label = tr!("open-3", file = file);
        let failed = |error: String| tr!("cannot-open", file = file, error = crate::why(&error));
        if let Some(picture) = self.picture().filter(|_| as_layer) {
            let doc = crate::clip_io::read_for_editing(bytes).map_err(failed)?;
            if !self.layer_import_editable(&cx.world.arena, doc.root.children.len()) {
                return Err(tr!("timeline-import-locked"));
            }
            let current = self.doc().and_then(|doc| doc.layer);
            let (edit, report) =
                crate::clip_io::into_picture(&cx.world.arena, picture, current, &doc, &label)
                    .map_err(failed)?;
            if Self::apply(cx, edit) && !report.exact() {
                let summary = report.summary();
                self.files.review.clip(picture, file, &summary);
                cx.notify(tr!("clip-report-opened", file = file, summary = summary));
            }
            return Ok(());
        }
        let (edit, picture, report) = crate::clip_io::open(bytes, name, &label).map_err(failed)?;
        if Self::apply(cx, edit) {
            self.activate(&cx.world.arena, picture);
            self.show_imported_timeline(&cx.world.arena, picture, None);
            self.saved_at.insert(picture, cx.history.cursor());
            self.stroke_marks.saved_now(picture, cx.arena());
            self.opened_from(
                picture,
                super::saving::SaveTarget::ClipAsk(path.to_path_buf()),
            );
            self.files.clip_stamps.insert(
                picture,
                (
                    path.to_path_buf(),
                    sue_platform::fs::project::Stamp::of_bytes(bytes),
                ),
            );
            if let Some(top) = doc::layers(&cx.world.arena, picture)
                .iter()
                .rev()
                .find(|info| !doc::is_folder(&cx.world.arena, info.id))
                .map(|info| info.id)
                && let Some(doc) = self.doc_mut()
                && doc.layer.is_none()
            {
                doc.layer = Some(top);
            }
            if !report.exact() {
                cx.notify(tr!(
                    "clip-report-opened",
                    file = file,
                    summary = report.summary()
                ));
            }
            cx.notify(tr!("open-comic-available", file = file));
        }
        Ok(())
    }

    /// Opens layered `psd` as a new canvas at `dpi`, or into the current
    /// one above the current layer. Answers the new canvas.
    fn open_layers(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        file: &str,
        source: photoshop::Source<'_>,
        as_layer: bool,
    ) -> Result<Option<EntityId>, String> {
        let psd = source.document;
        if let Some(picture) = self.picture().filter(|_| as_layer) {
            let below = self.doc().and_then(|doc| doc.layer);
            let parent = below.and_then(|layer| doc::folder_of(&cx.world.arena, layer));
            if !self.landing_editable(&cx.world.arena, parent, super::import_many::psd_cels(psd)) {
                return Err(tr!("timeline-import-locked"));
            }
            let edit = crate::psd_io::import(&cx.world.arena, picture, below, psd)?;
            if Self::apply(cx, edit) {
                self.files.review.photoshop(picture, file, &source);
            }
            return Ok(None);
        }
        let mut image = Entity::empty(name.to_owned(), class::IMAGE)
            .with_property(picture::WIDTH, i64::from(psd.width))
            .with_property(picture::HEIGHT, i64::from(psd.height))
            .with_property(picture::DPI, source.dpi)
            .with_property("sue.paint.psd_import", source.report());
        if psd.deep {
            image = image.with_property(picture::DEPTH, 16_i64);
        }
        let picture = image.id();
        let layers = crate::psd_io::import(&cx.world.arena, picture, None, psd)?;
        let edit = Batch::new(tr!("open-3", file = file))
            .then(SpawnEntity::new(image))
            .then(layers);
        if Self::apply(cx, edit) {
            self.activate(&cx.world.arena, picture);
            self.saved_at.insert(picture, cx.history.cursor());
            self.stroke_marks.saved_now(picture, cx.arena());
            if let Some(top) = doc::layers(&cx.world.arena, picture)
                .iter()
                .rev()
                .find(|info| !doc::is_folder(&cx.world.arena, info.id))
                .map(|info| info.id)
                && let Some(doc) = self.doc_mut()
            {
                doc.layer = Some(top);
            }
            return Ok(Some(picture));
        }
        Ok(None)
    }

    /// What an import from `path` is called. The next file dialog starts
    /// in its folder.
    fn import_name(&mut self, path: &Path) -> String {
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        path.file_stem().map_or_else(
            || tr!("imported"),
            |stem| stem.to_string_lossy().into_owned(),
        )
    }

    fn read_import(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
    ) -> Option<(String, Vec<u8>)> {
        let name = self.import_name(path);
        match sue_platform::fs::read(path) {
            Ok(bytes) => Some((name, bytes)),
            Err(error) => {
                cx.fail(tr!(
                    "cannot-read",
                    path = path.display(),
                    error = crate::why(&error)
                ));
                None
            }
        }
    }

    /// An MP4 or QuickTime movie as one layer that follows the timeline,
    /// its first picture and its sound on the frame shown now. A new animation gets it
    /// under the drawings, to trace over.
    fn import_movie_layer(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        new: Option<&doc::NewPicture>,
    ) -> Result<(), String> {
        let name = self.import_name(path);
        // On a canvas there is no use for more pixels than it has.
        let within = self
            .picture()
            .filter(|_| new.is_none())
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .and_then(picture::size);
        let found = crate::movie::read(path, within)?;
        let silent = matches!(found.sound, crate::movie::Sound::Left);
        let before = self.picture();
        if let Some(spec) = new {
            let spec = doc::NewPicture {
                width: found.first.width(),
                height: found.first.height(),
                ..spec.clone()
            };
            let rate = found.facts.rate;
            self.make_animation(cx, &spec, found.facts.length_at(rate), rate);
        }
        let Some(picture) = self
            .picture()
            .filter(|id| new.is_none() || Some(*id) != before)
        else {
            return Ok(());
        };
        let arena = &cx.world.arena;
        let below = if new.is_some() {
            doc::layers(arena, picture).first().map(|info| info.id)
        } else {
            self.layer()
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        let (edit, layer) = crate::anim::movie::import(arena, picture, below, &name, found, frame)?;
        if Self::apply(cx, edit) {
            self.show_timeline();
            if silent {
                cx.notify(tr!("movie-sound-left", name = name));
            }
            let track = crate::anim::timeline(&cx.world.arena, picture)
                .and_then(|sequence| crate::anim::setup::track_of_layer(sequence, layer));
            if new.is_none()
                && let Some(doc) = self.doc_mut()
            {
                doc.track = track.unwrap_or(doc.track);
                doc.layer = Some(layer);
                doc.picked.clear();
                doc.mask_edit = false;
            }
        }
        Ok(())
    }

    /// Decode before creating a canvas. New from Movie starts at the
    /// source rate and length, even when the clip is under 24 frames.
    pub(crate) fn import_movie(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        new: Option<&doc::NewPicture>,
    ) {
        if new.is_some() {
            self.start_work(cx, |paint, cx| paint.read_movie(cx, path, new));
        } else {
            self.read_movie(cx, path, None);
        }
    }

    fn read_movie(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        new: Option<&doc::NewPicture>,
    ) {
        if new.is_none() && !self.sequence_import_editable(&cx.world.arena) {
            return cx.fail(tr!("timeline-import-locked"));
        }
        if crate::movie::is_movie(path) {
            if let Err(error) = self.import_movie_layer(cx, path, new) {
                cx.fail(tr!(
                    "cannot-import",
                    name = self.import_name(path),
                    error = error
                ));
            }
            return;
        }
        let Some((name, bytes)) = self.read_import(cx, path) else {
            return;
        };
        let result = sue_io::decode_frames_at_rate(&bytes).and_then(|(frames, rate)| {
            let before = self.picture();
            if let Some(spec) = new {
                let mut spec = spec.clone();
                if let Some(first) = frames.first() {
                    (spec.width, spec.height) = (first.width(), first.height());
                }
                self.make_animation(cx, &spec, frames.len() as u32, rate);
            }
            let Some(picture) = self
                .picture()
                .filter(|id| new.is_none() || Some(*id) != before)
            else {
                return Ok(());
            };
            let (edit, track) = crate::anim::import_frames_at_rate(
                &cx.world.arena,
                picture,
                self.layer(),
                &name,
                &frames,
                rate,
            )?;
            if Self::apply(cx, edit) {
                self.show_timeline();
                if let Some(doc) = self.doc_mut() {
                    doc.track = track;
                }
            }
            Ok(())
        });
        if let Err(error) = result {
            cx.fail(tr!(
                "cannot-import",
                name = name,
                error = crate::why(&error)
            ));
        }
    }

    /// A picture for a node of the compositor, with every bit it has.
    pub(crate) fn read_node_picture(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((name, bytes)) = self.read_import(cx, path) else {
            return;
        };
        match photo::read(path, &file_name(path), &bytes, 0.0) {
            Ok(photo) => {
                let rgba = match photo.rgba.format() {
                    sue_core::PixelFormat::Rgba8 => photo.rgba,
                    _ => super::to_rgba(&photo.rgba),
                };
                self.node_picture_picked(cx, &name, rgba);
            }
            Err(error) => cx.fail(error),
        }
    }

    /// File, Import, Vector, Movie or Pattern from Image.
    pub(crate) fn import_file(&mut self, cx: &mut AppletContext<'_>, purpose: &str, path: &Path) {
        let Some(picture) = self.picture() else {
            return;
        };
        if purpose == "import-movie" {
            return self.import_movie(cx, path, None);
        }
        if !self.layer_import_editable(&cx.world.arena, 1) {
            return cx.fail(tr!("timeline-import-locked"));
        }
        let Some((name, bytes)) = self.read_import(cx, path) else {
            return;
        };
        let arena = &cx.world.arena;
        let below = self.doc().and_then(|doc| doc.layer);
        let size = arena
            .get_by_id(picture)
            .ok()
            .and_then(picture::size)
            .unwrap_or([1, 1]);
        let mut ignored = false;
        let made: Result<(doc::Edit, Option<EntityId>), String> = match purpose {
            "import-vector" => String::from_utf8(bytes)
                .map_err(|_| tr!("the-file-is-not-text"))
                .and_then(|text| sue_io::svg::parse_svg(&text))
                .and_then(|drawing| {
                    let lines = crate::vector::from_svg(&drawing, size);
                    let fills = crate::vector::fills::from_svg(&drawing, size);
                    let Some((spawns, id)) =
                        doc::add_vector_drawing(arena, picture, below, &name, &lines, fills)?
                    else {
                        return Err(tr!("the-drawing-has-no-lines"));
                    };
                    let edit = spawns.into_iter().fold(
                        doc::Edit::new(tr!("import-vector", name = name)),
                        doc::Edit::then,
                    );
                    Ok((edit, Some(id)))
                }),
            // It stays a pattern: a material layer whose size, angle and
            // place change later.
            _ => photo::read(path, &file_name(path), &bytes, 0.0).map(|photo| {
                ignored = photo.metadata.icc_ignored;
                let place = doc::Placement {
                    // From the canvas' top left corner.
                    at: [photo.rgba.width(), photo.rgba.height()].map(|v| v as f32 * 0.5),
                    scale: 1.0,
                    angle: 0.0,
                    tile: true,
                };
                let (edit, id) =
                    doc::new_material_layer(arena, picture, below, &name, photo.rgba, place);
                (
                    doc::Edit::new(tr!("pattern-from", name = name)).then(edit),
                    Some(id),
                )
            }),
        };
        match made {
            Ok((edit, layer)) => {
                if Self::apply(cx, edit) {
                    if ignored {
                        self.files
                            .review
                            .placed(picture, &file_name(path), false, ignored);
                        cx.notify(tr!("photo-profile-ignored", file = file_name(path)));
                    }
                    if let Some(layer) = layer
                        && let Some(doc) = self.doc_mut()
                    {
                        doc.layer = Some(layer);
                    }
                }
            }
            Err(error) => cx.fail(tr!(
                "cannot-import",
                name = name,
                error = crate::why(&error)
            )),
        }
    }

    /// Batch Export of canvases: every open canvas flattened to `path`'s
    /// format, each named after `path` and its canvas.
    pub(super) fn export_canvases(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let extension = path.extension().map_or_else(
            || "png".to_owned(),
            |ext| ext.to_string_lossy().to_ascii_lowercase(),
        );
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("canvas"), |stem| stem.to_string_lossy().into_owned());
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        self.last_dir = Some(dir.clone());
        let options = RenderOptions {
            paper: true,
            drafts: false,
        };
        let pictures: Vec<EntityId> = {
            let mut seen = Vec::new();
            for doc in &self.docs {
                if !seen.contains(&doc.picture) {
                    seen.push(doc.picture);
                }
            }
            seen
        };
        let mut written = 0;
        for picture in pictures {
            let arena = &cx.world.arena;
            let Some(flat) = self.flatten_picture_export(arena, picture, options) else {
                continue;
            };
            let name = canvas_export_name(arena, picture);
            let target = free_path(&dir.join(format!("{stem}-{name}.{extension}")));
            let press = self.proof_settings.for_press(arena, picture);
            let quality = jpeg_quality(cx);
            match sue_io::encode_for(
                &flat,
                &extension,
                quality,
                super::JXL_EFFORT,
                press.as_ref(),
            )
            .and_then(|bytes| {
                sue_platform::fs::write(&target, bytes).map_err(|error| error.to_string())
            }) {
                Ok(()) => written += 1,
                Err(error) => {
                    cx.fail(tr!(
                        "cannot-export-2",
                        name = name,
                        error = crate::why(&error)
                    ));
                    return;
                }
            }
        }
        cx.notify(tr!(
            "exported-canvases-to",
            dir = dir.display(),
            written = written
        ));
    }

    /// Goes back to where the picture was last saved or opened (File,
    /// Revert), as undoing step by step would; Redo brings the changes
    /// back.
    pub(crate) fn revert(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let Some(saved) = self.saved_at.get(&picture).copied() else {
            cx.fail(tr!("save-picture-first-revert-goes-back"));
            return;
        };
        let mut steps = 0;
        let mut at = cx.history.cursor();
        while at != saved {
            let Some(parent) = cx.history.parent(at) else {
                cx.fail(tr!("last-save-another-branch-history-pick"));
                return;
            };
            at = parent;
            steps += 1;
        }
        if steps == 0 {
            cx.notify(tr!("nothing-changed-since-last-save"));
            return;
        }
        for _ in 0..steps {
            if let Err(error) = cx.undo(false) {
                cx.fail(tr!("cannot-revert", error = crate::why(&error)));
                return;
            }
        }
        self.sync_docs(&cx.world.arena);
        self.files.reverted = Some((picture, cx.world.arena.revision()));
        cx.notify(tr!("reverted-changes-redo-brings-them-back", steps = steps));
    }

    /// Reads the recent pictures from the work Sue remembers (shared with
    /// the Hub and every studio) whenever it changed, into Open Recent.
    pub(super) fn load_recent(&mut self, cx: &AppletContext<'_>) {
        let revision = cx.work.revision();
        if self.recent_seen == Some(revision) {
            return;
        }
        self.recent_seen = Some(revision);
        self.recent_files = cx
            .work
            .recent()
            .filter(|file| opens(&file.path))
            .take(10)
            .map(|file| file.path.clone())
            .collect();
        crate::menus::set_recent(
            &mut self.menus,
            crate::menus::recent_items(&self.recent_files),
        );
    }

    /// Puts `path` first among the files Sue remembers.
    pub(super) fn remember_recent(cx: &mut AppletContext<'_>, path: &Path) {
        cx.request(ShellRequest::Remember {
            path: path.to_path_buf(),
            saved: false,
        });
    }
}

/// The pixels of the picture file `bytes` (read from `path`, named
/// `file`) as straight RGBA, and the format they had in the file.
///
/// `exposure` is for OpenEXR alone.
///
/// # Errors
/// If no format reads the file as pixels.
pub(super) fn read_pixels(
    path: &Path,
    file: &str,
    bytes: &[u8],
    exposure: f32,
) -> Result<(sue_core::PixelFormat, RasterTile2D), String> {
    let photo = photo::read(path, file, bytes, exposure)?;
    Ok((photo.format, photo.rgba))
}

/// A save that failed: `text` (what happened, in plain words), then that
/// the canvas is still open as it was, with a Save As... button to keep
/// it somewhere else.
pub(super) fn fail_save(cx: &mut AppletContext<'_>, text: &str) {
    cx.fail_with(
        format!("{text} {}", tr!("canvas-still-open")),
        tr!("save-as-ellipsis"),
        ShellRequest::AppletCommand {
            applet: AppletId::new(ID).expect("a valid id"),
            command: "file.save_as".to_owned(),
        },
    );
}

pub(super) fn jpeg_quality(cx: &AppletContext<'_>) -> u8 {
    cx.rice()
        .get_i64("io.jpeg_quality")
        .and_then(|quality| u8::try_from(quality).ok())
        .unwrap_or(90)
}

/// Where exports go without a dialog: `io.convert_dir`, or the home folder.
pub(crate) fn export_dir(cx: &AppletContext<'_>) -> PathBuf {
    let riced = cx.rice().get_str("io.convert_dir").unwrap_or("").trim();
    if riced.is_empty() {
        cx.catalog.folders.get("home").cloned().unwrap_or_default()
    } else {
        PathBuf::from(riced)
    }
}

/// `path`, or `name (2).ext` and so on if it exists.
pub(crate) fn free_path(path: &Path) -> PathBuf {
    if !sue_platform::fs::exists(path) {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let ext = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|candidate| !sue_platform::fs::exists(candidate))
        .unwrap_or_else(|| path.to_path_buf())
}

/// What Save As offers to save as, the default first: a `.clip` or a
/// Sue project (whichever `saves_clip` puts first), every flat picture
/// format, then the layered Photoshop documents, last as Clip Studio
/// lists them.
fn save_as_types(saves_clip: bool) -> Vec<FileType> {
    let clip = FileType::new(&tr!("clip-studio-paint-file"), &["clip"]);
    let sue = FileType::new(&tr!("sue-project"), &["sue"]);
    let mut types = if saves_clip {
        vec![clip, sue]
    } else {
        vec![sue, clip]
    };
    types.extend(
        sue_io::PICTURE_SAVE_TYPES
            .iter()
            .map(|(what, extensions)| FileType::new(what, extensions)),
    );
    types.push(FileType::new(&tr!("aseprite-file"), &["aseprite"]));
    types.extend([
        FileType::new(&tr!("photoshop-big-document"), &["psb"]),
        FileType::new(&tr!("photoshop-document"), &["psd"]),
    ]);
    types
}

/// Shows `path` selected in the system's file manager.
pub(super) fn reveal_file(cx: &mut AppletContext<'_>, path: &Path) {
    cx.request(ShellRequest::Command(format!(
        "reveal-file:{}",
        path.display()
    )));
}

/// The file name of `path`, for messages.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::save_as_types;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn import_and_mobile_new_from_movie_use_the_source_rate_and_short_length() {
        use crate::anim;
        use sue_core::{EntityId, PixelFormat, RasterTile2D, Rate};
        use sue_platform::fs;

        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            let path = std::env::temp_dir().join(format!("sue-movie-{}.avi", EntityId::new()));
            let original = paint.picture().unwrap();
            let depth = cx.history.depth();
            fs::write(&path, b"invalid").unwrap();
            paint.new_from_movie(&path, cx);
            assert_eq!(paint.picture(), Some(original));
            assert_eq!(cx.history.depth(), depth);

            let mut settings = sue_io::MovieSettings::new(8, 8, 24);
            settings.rate = (30_000, 1001);
            let mut avi = sue_io::MjpegAvi::sink(settings).unwrap();
            for shade in [0, 255] {
                let bytes = [shade, 40, 60, 255].repeat(64);
                avi.write_frame(
                    &RasterTile2D::from_bytes(8, 8, PixelFormat::Rgba8, bytes).unwrap(),
                )
                .unwrap();
            }
            fs::write(&path, avi.finish()).unwrap();
            paint.import_file(cx, "import-movie", &path);
            paint.new_from_movie(&path, cx);
            fs::remove_file(&path).unwrap();
            let created = paint.picture().unwrap();
            assert_ne!(created, original);
            for picture in [original, created] {
                let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
                assert_eq!(sequence.rate, Rate::FPS_29_97);
                assert_eq!(anim::length(&cx.world.arena, picture), 2);
            }
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_pattern_from_an_image_repeats_from_the_corner_and_stays_one() {
        use crate::composite::{RenderOptions, render};
        use crate::doc;
        use sue_core::{EntityId, PixelFormat, RasterTile2D};
        use sue_platform::fs;

        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            // Three by one, so its middle is between pixels' edges.
            let pixels = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
            let source =
                RasterTile2D::from_bytes(3, 1, PixelFormat::Rgba8, pixels.concat()).unwrap();
            let path = std::env::temp_dir().join(format!("sue-pattern-{}.png", EntityId::new()));
            fs::write(&path, sue_io::encode_as(&source, "png", 100, 1).unwrap()).unwrap();
            paint.import_file(cx, "import-pattern", &path);
            fs::remove_file(&path).unwrap();
            let layer = paint.layer().unwrap();
            let picture = paint.picture().unwrap();
            let shown = render(
                &cx.world.arena,
                picture,
                [0, 0, 7, 2],
                RenderOptions::default(),
            );
            for (index, pixel) in shown.as_chunks::<4>().0.iter().enumerate() {
                assert_eq!(*pixel, pixels[index % 7 % 3], "{index}");
            }
            let entity = cx.world.arena.get_by_id(layer).unwrap();
            assert!(doc::Placement::of(entity).tile);
            assert_eq!(doc::material_image(&cx.world.arena, layer), Some(&source));
        });
    }

    #[test]
    fn save_as_offers_every_picture_and_the_photoshop_documents_last() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        for saves_clip in [true, false] {
            let types = save_as_types(saves_clip);
            let first = &types[0].extensions[0];
            assert_eq!(first, if saves_clip { "clip" } else { "sue" });
            let names: Vec<&str> = types.iter().map(|kind| kind.name.as_str()).collect();
            assert_eq!(
                &names[names.len() - 2..],
                ["Photoshop Big Document", "Photoshop Document"]
            );
            for extension in ["png", "jpg", "gif", "qoi", "ico", "ppm", "psd", "psb"] {
                assert!(
                    types
                        .iter()
                        .any(|kind| kind.extensions.iter().any(|found| found == extension)),
                    "{extension}"
                );
            }
        }
    }
}
