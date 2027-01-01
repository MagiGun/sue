//! The File menu's commands: canvases, saving, import and export,
//! printing, the settings dialogs, and leaving.
//!
//! Each command is one entry of [`COMMANDS`] with its own `run` and
//! `state`, its label key, default chords, icon and flags. Which of them
//! Auto Actions may record and which leave the canvas are also listed by
//! name in [`RECORDABLE`] and [`LEAVES_CANVAS`], which set those flags of
//! the table; a test holds the lists and the flags to each other.

use std::path::PathBuf;

use sue_core::Value;
use sue_wm::{
    AppletContext, Call, Command, Facts, FilePick, FileType, Flags, ItemState, ShellRequest,
};

use super::{doc_open, flag, when};
use crate::dialogs::{Dialog, PressureDialog};
use crate::doc::NewPicture;
use crate::studio::{Clip, SuePaint, export_dir, me_id};

/// The commands of this group that Auto Actions may record: none. Saving,
/// exporting, importing and opening dialogs ask for files or settings a
/// recorded action cannot replay, and quitting is never a step of one.
pub(crate) const RECORDABLE: &[&str] = &[];

/// The commands of this group that close the canvas, print, or leave Sue
/// Paint, so a test that runs every command on a canvas skips them.
pub(crate) const LEAVES_CANVAS: &[&str] = &[
    "file.start_page",
    "file.close",
    "file.print",
    "file.leave",
    "app.quit",
];

// ----- How the items look ------------------------------------------------------

/// Checked while the canvas records its timelapse.
fn recording_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    paint.doc().map_or(ItemState::off(), |doc| {
        flag(
            facts
                .arena
                .get_by_id(doc.picture)
                .ok()
                .and_then(|entity| entity.property(crate::timelapse::RECORD))
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )
    })
}

/// Works while something is copied.
fn clipboard_state(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(paint.clipboard.is_some())
}

// ----- What they do --------------------------------------------------------------

/// Where a file dialog that opens something starts: the folder used last,
/// else the home folder.
fn open_dir(paint: &SuePaint, cx: &AppletContext<'_>) -> Option<PathBuf> {
    paint
        .last_dir
        .clone()
        .or_else(|| cx.catalog.folders.get("home").cloned())
}

/// The name of the canvas in front, or `fallback`.
fn picture_name(paint: &SuePaint, cx: &AppletContext<'_>, fallback: &str) -> String {
    paint
        .picture()
        .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
        .map_or_else(|| fallback.to_owned(), |entity| entity.name().to_owned())
}

/// The picture formats Sue saves, as a file dialog lists them.
fn picture_types() -> Vec<FileType> {
    sue_io::PICTURE_SAVE_TYPES
        .iter()
        .map(|(what, extensions)| FileType::new(what, extensions))
        .collect()
}

/// The launcher's Start Page is gone: the command, under the name
/// shortcuts saved, goes back to the Hub as File, Back to the Hub
/// (`file.leave`) does, and offers it in the palette.
fn start_page(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = None;
    cx.request(ShellRequest::Hub);
}

fn new(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = Some(Dialog::New(paint.new_dialog()));
}

/// A canvas the size of what was copied, with it pasted in.
fn new_from_clipboard(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(clip) = paint.clipboard.clone() else {
        return;
    };
    let spec = NewPicture {
        name: tr!("illustration"),
        width: clip.raster.width(),
        height: clip.raster.height(),
        dpi: 72.0,
        paper: Some(sue_core::Color::srgb8(255, 255, 255)),
        timelapse: false,
        deep: clip.raster.is_deep(),
    };
    paint.start_work(cx, |paint, cx| paint.make_picture(cx, &spec));
    paint.clipboard = Some(Clip {
        origin: [0, 0],
        ..clip.clone()
    });
    paint.paste(cx, &tr!("pasted"));
    paint.clipboard = Some(clip);
}

fn open(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.pick_image(cx, false);
}

fn comic_pages(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let label = tr!("open-comic-choose");
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), "comic-pages", &label)
            .types(vec![
                FileType::new(&label, &["cmc", "clip"]),
                FileType::new(&tr!("open-comic-index"), &["cmc"]),
                FileType::new(&tr!("open-comic-page"), &["clip"]),
            ])
            .starting_in(open_dir(paint, cx))
            .many(),
    ));
}

fn clear_recent(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    for path in std::mem::take(&mut paint.recent_files) {
        cx.request(ShellRequest::Forget(path));
    }
}

/// Open Recent's entries: `file.recent.open.<n>` opens the n-th file.
fn open_recent(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let Some(path) = call
        .arg
        .parse::<usize>()
        .ok()
        .and_then(|index| paint.recent_files.get(index))
        .cloned()
    else {
        return;
    };
    if sue_platform::fs::exists(&path) {
        paint.open_picked(cx, &path, false);
    } else {
        cx.fail(tr!("is-gone", path = path.display()));
        cx.request(ShellRequest::Forget(path));
    }
}

fn close(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.request_close();
}

/// Save: the project, or the file the canvas was opened from (see
/// `studio/saving.rs`).
fn save(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.save(cx);
}

/// Export Back to the Same .clip, with a review if conversion is lossy.
fn export_clip_back(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.export_clip_back(cx);
}

/// Works while the canvas in front came from a `.clip`.
fn clip_back_state(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(
        paint
            .picture()
            .is_some_and(|picture| paint.clip_paths.contains_key(&picture)),
    )
}

fn save_as(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.save_as(cx);
}

/// Save Duplicate, `.clip`: the canvas as a Clip Studio file.
fn duplicate_clip(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.duplicate_clip(cx);
}

/// Export as a flat picture: the format is the last part of the name
/// (`file.export.png` writes a PNG).
fn export_flat(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    let extension = call.name.rsplit('.').next().unwrap_or("png");
    paint.export(cx, extension);
}

/// File, Export Animation, Audio: the timeline's sound mixed, through
/// the sound page of the export settings dialog.
fn export_audio(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.export_audio(cx);
}

/// Works while the timeline of the canvas in front has sound to hear.
fn sound_state(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(paint.has_sound(facts.arena))
}

/// File, Batch Convert Pictures: picture files to other picture files,
/// in the background.
fn batch_convert(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.batch_convert(cx);
}

/// File, Show in Folder: the canvas's file in the file manager.
fn show_in_folder(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.show_in_folder(cx);
}

/// Works while the canvas in front has a file.
fn file_state(paint: &SuePaint, _: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(paint.file_of_canvas().is_some())
}

fn export_psd(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.export_psd(cx, false);
}

fn export_psb(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.export_psd(cx, true);
}

fn revert(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.revert(cx);
}

fn place_image(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.image_dialog(cx, true, true);
}

fn import_image(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.pick_image(cx, true);
}

fn import_layers(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(
            Some(me_id()),
            "import-layers",
            &tr!("import-image-as-separate-layers"),
        )
        .extensions(&[
            "clip", "psd", "psb", "png", "jpg", "jpeg", "jxl", "webp", "tif", "tiff", "exr", "bmp",
            "aseprite", "ase",
        ])
        .many()
        .starting_in(start),
    ));
}

/// A picture cut into the cels of a new animation.
fn import_sprites(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(
            Some(me_id()),
            "sprite-sheet-in",
            &tr!("import-sprite-sheet"),
        )
        .extensions(&["png", "gif", "webp", "bmp", "tga", "qoi", "jxl"])
        .starting_in(start),
    ));
}

/// Clip Studio Paint EX's Batch import: every picture in a folder, one a
/// page.
fn import_batch(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), "batch-import", &tr!("batch-import"))
            .folder()
            .starting_in(start),
    ));
}

/// Choose a timing format even on platforms without a file type menu.
fn exposure_sheet(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if paint.timeline_here(&cx.world.arena).is_none() {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
        return;
    }
    let csv = FileType::new(&tr!("exposure-sheet-csv"), &["csv"]);
    let digital = FileType::new(&tr!("xdts-file"), &["xdts"]);
    let (types, pick) = if call.name == "file.import.exposure_sheet" {
        (
            vec![FileType::new(&tr!("exposure-sheet"), &["csv", "xdts"])],
            FilePick::open(Some(me_id()), "exposure-sheet-in", &tr!("exposure-sheet")),
        )
    } else {
        let xdts = call.name == "file.export.xdts";
        let name = picture_name(paint, cx, &tr!("animation"));
        let (kind, ext) = if xdts {
            (digital, "xdts")
        } else {
            (csv, "csv")
        };
        let pick = FilePick::save(
            Some(me_id()),
            "exposure-sheet-out",
            &tr!("exposure-sheet"),
            &format!("{name}.{ext}"),
        );
        (vec![kind], pick)
    };
    let pick = pick.types(types).starting_in(paint.last_dir.clone());
    if call.name == "file.export.exposure_sheet" {
        paint.ask_sheet_csv(cx, pick);
    } else {
        cx.request(ShellRequest::PickFile(pick));
    }
}

/// Import a pattern, a vector drawing or a movie onto the canvas.
fn import_onto_canvas(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    if paint.picture().is_none() {
        cx.fail(tr!("open-make-canvas-first"));
        return;
    }
    let movies = crate::mobile::movie_files();
    let (purpose, title, extensions): (&str, String, &[&str]) = match call.name {
        "file.import.vector" => ("import-vector", tr!("import-vector-2"), &["svg"]),
        "file.import.movie" => ("import-movie", tr!("import-movie-2"), &movies),
        _ => (
            "import-pattern",
            tr!("pattern-from-image"),
            &[
                "png", "jpg", "jpeg", "jxl", "webp", "bmp", "tif", "tiff", "exr",
            ],
        ),
    };
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), purpose, &title)
            .extensions(extensions)
            .starting_in(start),
    ));
}

/// Chooses the picture of a new node in the Node Compositor.
pub(crate) fn pick_node_picture(paint: &SuePaint, cx: &mut AppletContext<'_>) {
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), "node-picture", &tr!("node-picture"))
            .extensions(&[
                "png", "jpg", "jpeg", "jxl", "webp", "bmp", "tif", "tiff", "exr",
            ])
            .starting_in(open_dir(paint, cx)),
    ));
}

/// Import audio onto the canvas's timeline.
fn import_audio(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint
        .picture()
        .and_then(|picture| crate::anim::timeline(&cx.world.arena, picture))
        .is_none()
    {
        cx.fail(tr!("make-timeline-first-animation-timeline-new"));
        return;
    }
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), "anim-audio", &tr!("import-audio-2"))
            // A movie's sound comes in by itself.
            .extensions(&[
                "wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "mp4", "mov", "m4v",
            ])
            .starting_in(start),
    ));
}

fn import_3d(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let start = open_dir(paint, cx);
    cx.request(ShellRequest::PickFile(
        FilePick::open(Some(me_id()), "model3d", &tr!("import-3d-data"))
            .extensions(&crate::model3d::EXTENSIONS)
            .starting_in(start),
    ));
}

/// File, Import, Pose Scanner: a photo poses the 3D drawing figure that
/// is picked, as the figure's own Pose Scanner button does. With no
/// figure picked, a new one is made first (one step that undoes), then
/// the photo is asked for.
fn import_pose_scanner(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let picked = paint.layer().is_some_and(|layer| {
        crate::figure::of_layer(&cx.world.arena, layer)
            .and_then(|model| cx.world.arena.get_by_id(model).ok())
            .is_some_and(|model| crate::figure::Body::of(model).kind == crate::figure::Kind::Body)
    });
    if !picked {
        let name = tr!("drawing-figure");
        paint.add_3d_layer(cx, &name, crate::figure::new_model(&name));
    }
    paint.once_done(cx, |paint, cx| paint.pick_scan(cx, false));
}

/// Export an animation as a movie, an animated picture or a picture
/// sequence.
fn export_animation(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.ask_export_animation(cx, call.name);
}

/// The exports added to the queue.
fn render_queue(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.queue.open = crate::studio::queue::offered();
}

/// Export each animation cel as a picture: its settings first.
fn export_cels(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_export_cels(cx);
}

/// Fanzine Printing Data: the pages of the story for a printer.
fn export_fanzine(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.ask_fanzine(cx);
}

/// Batch export: a story's pages, else every open canvas.
fn export_batch(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.story_here(&cx.world.arena).is_some() {
        paint.story_command("story.export_pages", cx);
        return;
    }
    let start = paint.last_dir.clone().unwrap_or_else(|| export_dir(cx));
    cx.request(ShellRequest::PickFile(
        FilePick::save(
            Some(me_id()),
            "batch",
            &tr!("batch-export-every-open-canvas"),
            &tr!("canvas-png"),
        )
        .types(picture_types())
        .starting_in(Some(start)),
    ));
}

fn export_book(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.ask_export_book(cx, call.name == "file.export.epub");
}

fn export_webtoon(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.open_export_webtoon(cx);
}

/// Clip Studio Paint's Export vectors: the vector layers' lines as an
/// SVG drawing.
fn export_vectors(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if paint.picture().is_none() {
        return;
    }
    let name = picture_name(paint, cx, &tr!("picture"));
    cx.request(ShellRequest::PickFile(
        FilePick::save(
            Some(me_id()),
            "vectors",
            &tr!("export-vectors"),
            &format!("{name}.svg"),
        )
        .types(vec![FileType::new(&tr!("svg-drawing"), &["svg"])])
        .starting_in(paint.last_dir.clone()),
    ));
}

/// Keep saving separate files out of recorded actions. Replaying a
/// brush or pose should not start an export on its own.
fn export_textures(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    if !paint.can_export_model_textures(&cx.world.arena) {
        return;
    }
    let name = picture_name(paint, cx, &tr!("picture"));
    cx.request(ShellRequest::PickFile(
        FilePick::save(
            Some(me_id()),
            "model-textures",
            &tr!("model-textures-menu"),
            &format!("{name}.zip"),
        )
        .types(vec![FileType::new(&tr!("model-textures-zip"), &["zip"])])
        .starting_in(paint.last_dir.clone()),
    ));
}

/// Clip Studio Paint's Export layer comp: each comp a picture.
fn export_layer_comps(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let Some(picture) = paint.picture() else {
        return;
    };
    if crate::comps::read(&cx.world.arena, picture).is_empty() {
        cx.notify(tr!("no-layer-comps-yet"));
        return;
    }
    let name = picture_name(paint, cx, &tr!("picture"));
    cx.request(ShellRequest::PickFile(
        FilePick::save(
            Some(me_id()),
            "layer-comps",
            &tr!("export-layer-comps"),
            &format!("{name}.png"),
        )
        .types(picture_types())
        .starting_in(paint.last_dir.clone()),
    ));
}

/// Record Timelapse: turns the canvas's recording on, or asks before it
/// stops (studio/media.rs); each switch is a step that undoes.
fn record_timelapse(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.toggle_timelapse(cx);
}

fn export_timelapse(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.open_timelapse_export(cx);
}

fn preflight(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.open_preflight(&cx.world.arena);
}

fn print_settings(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = Some(Dialog::Print(paint.print, false, None));
}

fn print(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = Some(Dialog::Print(paint.print, true, None));
}

/// Sue Paint's preferences are its page of Settings.
fn preferences(_: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    cx.request(ShellRequest::OpenSettings(Some(
        crate::studio::ID.to_owned(),
    )));
}

fn shortcuts(_: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    cx.request(ShellRequest::OpenSettings(Some("keymaps".to_owned())));
}

fn modifiers(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let map = paint.modifier_map(cx).clone();
    let tool = paint.toolbox.tool();
    paint.dialog = Some(Dialog::Modifiers(Box::new(
        crate::dialogs::ModifiersDialog::new(map, tool),
    )));
}

fn command_bar(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.panels.command_bar = true;
    paint.dialog = Some(Dialog::CommandBar(crate::dialogs::BarDialog::new(
        crate::dialogs::BarTarget::CommandBar,
    )));
}

/// Manage Fonts: Sue's shared font list, the one every font menu of Sue
/// shows.
fn manage_fonts(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = Some(Dialog::Fonts(sue_wm::fonts::FontManager::open()));
}

fn pressure(paint: &mut SuePaint, _: &mut AppletContext<'_>, _: Call<'_>) {
    paint.dialog = Some(Dialog::Pressure(PressureDialog::new(paint.pen_curve)));
}

fn leave(_: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    cx.request(ShellRequest::Hub);
}

fn quit(_: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    cx.request(ShellRequest::Command("app.quit".to_owned()));
}

// ----- The table -----------------------------------------------------------------

/// `true` if `names` holds `name` (a `const` look-up, so the lists above
/// set the flags of the table below).
const fn listed(names: &[&str], name: &str) -> bool {
    let mut index = 0;
    while index < names.len() {
        let (a, b) = (names[index].as_bytes(), name.as_bytes());
        if a.len() == b.len() {
            let mut at = 0;
            while at < a.len() && a[at] == b[at] {
                at += 1;
            }
            if at == a.len() {
                return true;
            }
        }
        index += 1;
    }
    false
}

/// The flags [`RECORDABLE`] and [`LEAVES_CANVAS`] give `name`.
const fn listed_flags(name: &str) -> Flags {
    let recordable = if listed(RECORDABLE, name) {
        Flags::RECORDABLE
    } else {
        Flags::NONE
    };
    let leaves = if listed(LEAVES_CANVAS, name) {
        Flags::LEAVES_CANVAS
    } else {
        Flags::NONE
    };
    recordable.with(leaves)
}

/// A command of this group that always works, with its icon, and the
/// flags its name has in the lists.
const fn on(
    name: &'static str,
    label: &'static str,
    icon: &'static str,
    run: fn(&mut SuePaint, &mut AppletContext<'_>, Call<'_>),
) -> Command<SuePaint> {
    Command::new(name, label, "file", run)
        .icon(icon)
        .with(listed_flags(name))
}

/// A command of this group that works while a canvas is open.
const fn c(
    name: &'static str,
    label: &'static str,
    icon: &'static str,
    run: fn(&mut SuePaint, &mut AppletContext<'_>, Call<'_>),
) -> Command<SuePaint> {
    on(name, label, icon, run).state(doc_open)
}

pub(super) const COMMANDS: &[Command<SuePaint>] = &[
    // Not in the command palette: Sue's own "Sue START" is there.
    on("file.start_page", "back-to-the-hub", "home", start_page).with(Flags::HIDDEN),
    on("file.new", "new-ellipsis", "file-new", new).keys("Ctrl+N"),
    on(
        "file.new_endless",
        "new-endless-canvas",
        "doc-endless",
        |paint, cx, _| paint.new_endless(cx),
    ),
    on(
        "file.new_avatar",
        "avatar-new",
        "file-new",
        |paint, cx, _| paint.new_avatar(cx),
    )
    .search_as("avatar-terms"),
    c(
        "file.new_clipboard",
        "create-new-from-clipboard",
        "paste",
        new_from_clipboard,
    )
    .state(clipboard_state),
    on(
        "file.new_from_movie",
        "create-new-from-movie",
        "film",
        |paint, cx, _| paint.pick_movie(cx),
    ),
    on("file.open", "open-picture-ellipsis", "file-open", open),
    on("file.comic_pages", "open-comic", "doc-comic", comic_pages),
    c(
        "file.recover_lettering",
        "lettering-original-title",
        "info",
        |paint, cx, _| {
            if let Some(pic) = paint.picture() {
                let review = crate::clip_io::lettering::preview(&cx.world.arena, pic);
                paint.dialog = Some(Dialog::RecoverLettering(Box::new(review)));
            }
        },
    ),
    on(
        "file.import_report",
        "open-comic-report",
        "info",
        |paint, _, _| paint.show_import_report(),
    )
    .state(|paint, _, _| when(paint.doc().is_some() || paint.files.has_brush_report())),
    c(
        "file.recent.clear",
        "clear-recent-files",
        "recent",
        clear_recent,
    ),
    c("file.close", "close", "close", close).keys("Ctrl+W"),
    on("file.save", "save", "save", save),
    on(
        "file.shared_folder",
        "shared-folder-ellipsis",
        "folder",
        |_, cx, _| cx.request(ShellRequest::Shared(sue_wm::shared::SharedAsk::Window)),
    )
    .state(|_, _, _| when(sue_wm::shared::possible())),
    on("file.save_as", "save-as-ellipsis", "save-as", save_as)
        .keys("Ctrl+Shift+S or Ctrl+Alt+S or Alt+Shift+S"),
    c(
        "file.duplicate.clip",
        "clip-clip-studio-format-ellipsis",
        "duplicate",
        duplicate_clip,
    ),
    c("file.export.bmp", "bmp-bmp-ellipsis", "export", export_flat),
    c(
        "file.export.jpg",
        "jpg-jpeg-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.png",
        "export-as-png-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.tif",
        "tif-tiff-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.tga",
        "tga-targa-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.webp",
        "webp-webp-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.psb",
        "psb-photoshop-big-ellipsis",
        "export",
        export_psb,
    ),
    c(
        "file.export.psd",
        "psd-photoshop-document-ellipsis",
        "export",
        export_psd,
    ),
    c(
        "file.export.jxl",
        "jxl-jpeg-xl-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.exr",
        "exr-openexr-ellipsis",
        "export",
        export_flat,
    ),
    c(
        "file.export.clip_back",
        "export-back-to-the-same-clip",
        "export",
        export_clip_back,
    )
    .state(clip_back_state),
    c("file.revert", "revert", "reload", revert),
    c(
        "file.place_image",
        "place-image-ellipsis",
        "import",
        place_image,
    ),
    c(
        "file.import.image",
        "image-ellipsis",
        "import",
        import_image,
    ),
    c(
        "file.import.layers",
        "image-as-separate-layers-ellipsis",
        "layers",
        import_layers,
    ),
    c(
        "file.import.sprite_sheet",
        "sprite-sheet-ellipsis",
        "view-grid",
        import_sprites,
    ),
    c(
        "file.import.batch",
        "batch-import-ellipsis",
        "folder-open",
        import_batch,
    ),
    c(
        "file.import.exposure_sheet",
        "exposure-sheet-ellipsis",
        "table",
        exposure_sheet,
    ),
    c(
        "file.import.pattern",
        "pattern-from-image-ellipsis",
        "material-pattern",
        import_onto_canvas,
    ),
    c(
        "file.import.vector",
        "vector-ellipsis",
        "draw",
        import_onto_canvas,
    ),
    c("file.import.audio", "audio-ellipsis", "audio", import_audio),
    c(
        "file.import.movie",
        "movie-ellipsis",
        "film",
        import_onto_canvas,
    ),
    c("file.import.3d", "n-3d-data-ellipsis", "cube", import_3d),
    c(
        "file.export.gif",
        "animated-gif-ellipsis",
        "film",
        export_animation,
    ),
    c(
        "file.export.apng",
        "animated-sticker-apng-ellipsis",
        "film",
        export_animation,
    ),
    c(
        "file.export.webp_animation",
        "animated-webp-ellipsis",
        "film",
        export_animation,
    ),
    c(
        "file.export.sprite_sheet",
        "sprite-sheet-ellipsis",
        "view-grid",
        export_animation,
    ),
    c("file.export.xdts", "export-xdts", "table", exposure_sheet),
    c(
        "file.export.exposure_sheet",
        "export-sheet-csv",
        "table",
        exposure_sheet,
    ),
    c(
        "file.export.movie",
        "movie-ellipsis",
        "film",
        export_animation,
    ),
    c(
        "file.export.sequence",
        "image-sequence-ellipsis",
        "picture-list",
        export_animation,
    ),
    c("file.export.queue", "render-queue", "film", render_queue),
    c(
        "file.export.cels",
        "animation-cels-ellipsis",
        "cel",
        export_cels,
    ),
    c(
        "file.export.batch",
        "batch-export-ellipsis",
        "export",
        export_batch,
    ),
    c(
        "file.export.pdf",
        "export-as-pdf-ellipsis",
        "export-pdf",
        export_book,
    ),
    c(
        "file.export.epub",
        "export-as-epub-ellipsis",
        "book",
        export_book,
    ),
    c(
        "file.export.fanzine",
        "fanzine-ellipsis",
        "book",
        export_fanzine,
    ),
    c("file.preflight", "preflight-ellipsis", "book", preflight),
    c(
        "file.export.webtoon",
        "export-webtoon-ellipsis",
        "doc-webtoon",
        export_webtoon,
    ),
    c(
        "file.export.vectors",
        "export-vectors-ellipsis",
        "export",
        export_vectors,
    ),
    c(
        "file.export.layer_comps",
        "export-layer-comps-ellipsis",
        "layers",
        export_layer_comps,
    ),
    on(
        "file.export.textures",
        "model-textures-menu",
        "export",
        export_textures,
    )
    .state(|paint, facts, _| when(paint.can_export_model_textures(facts.arena))),
    c(
        "file.timelapse.record",
        "record-timelapse-2",
        "history",
        record_timelapse,
    )
    .state(recording_state),
    c(
        "file.timelapse.export",
        "export-timelapse-ellipsis",
        "film",
        export_timelapse,
    ),
    c(
        "file.print_settings",
        "print-settings-ellipsis",
        "settings",
        print_settings,
    ),
    c("file.print", "print-ellipsis", "print", print).keys("Ctrl+P"),
    on(
        "file.preferences",
        "preferences-ellipsis",
        "settings",
        preferences,
    )
    .keys("Ctrl+K"),
    on(
        "file.shortcuts",
        "shortcut-settings-ellipsis",
        "keyboard",
        shortcuts,
    )
    .keys("Ctrl+Alt+Shift+K"),
    c(
        "file.modifiers",
        "modifier-key-settings-ellipsis",
        "keyboard",
        modifiers,
    )
    .keys("Ctrl+Alt+Shift+Y"),
    c(
        "file.command_bar",
        "command-bar-settings-ellipsis",
        "palette-command-bar",
        command_bar,
    ),
    on(
        "file.pressure",
        "pen-pressure-settings-ellipsis",
        "pressure-curve",
        pressure,
    ),
    on("file.leave", "back-to-the-hub", "home", leave),
    on("app.quit", "quit-sue", "window-close", quit),
    Command::family("file.recent.open.", "open-recent", "file", open_recent)
        .icon("recent")
        .state(doc_open),
    // Added for the tutorials (gap CC-12, CT-35). P3-2 puts them in the
    // File menu (Manage Fonts after Modifier Key Settings, Pose Scanner
    // under Import); until then the command palette offers them.
    on(
        "file.fonts",
        "manage-fonts-ellipsis",
        "tool-text",
        manage_fonts,
    ),
    c(
        "file.import.scan",
        "scan-ellipsis",
        "document",
        |paint, cx, _| paint.ask_scan(cx),
    )
    .state(|_, _, _| when(sue_platform::scan::available())),
    c(
        "file.import.pose_scanner",
        "pose-scanner-from-image-ellipsis",
        "material-pose",
        import_pose_scanner,
    ),
    // Files in Sue Paint (P4-13): the formats Save Duplicate gained, the
    // timeline's sound out, Batch Convert Pictures and Show in Folder.
    c(
        "file.duplicate.gif",
        "gif-gif-ellipsis",
        "duplicate",
        export_flat,
    ),
    c(
        "file.duplicate.qoi",
        "qoi-qoi-ellipsis",
        "duplicate",
        export_flat,
    ),
    c(
        "file.duplicate.ico",
        "ico-icon-ellipsis",
        "duplicate",
        export_flat,
    ),
    c(
        "file.duplicate.ppm",
        "ppm-portable-pixmap-ellipsis",
        "duplicate",
        export_flat,
    ),
    c("file.export.audio", "audio-ellipsis", "audio", export_audio).state(sound_state),
    on(
        "file.batch_convert",
        "batch-convert-pictures-ellipsis",
        "files",
        batch_convert,
    ),
    c(
        "file.show_in_folder",
        "show-in-folder",
        "folder-reveal",
        show_in_folder,
    )
    .state(file_state),
];

#[cfg(test)]
mod tests {
    use sue_wm::Flags;
    use sue_wm::icons::Icon;

    use super::{COMMANDS, LEAVES_CANVAS, RECORDABLE};

    #[test]
    fn every_entry_has_an_icon_of_the_shared_set() {
        for command in COMMANDS {
            assert_eq!(command.group, "file", "{}", command.name);
            assert!(
                Icon::from_name(command.icon).is_some(),
                "{}: no icon is called {:?}",
                command.name,
                command.icon
            );
        }
    }

    #[test]
    fn the_lists_and_the_flags_say_the_same() {
        for command in COMMANDS {
            assert_eq!(
                command.flags.has(Flags::RECORDABLE),
                RECORDABLE.contains(&command.name),
                "{} recordable",
                command.name
            );
            assert_eq!(
                command.flags.has(Flags::LEAVES_CANVAS),
                LEAVES_CANVAS.contains(&command.name),
                "{} leaves the canvas",
                command.name
            );
        }
        for name in RECORDABLE.iter().chain(LEAVES_CANVAS) {
            assert!(
                COMMANDS.iter().any(|command| command.name == *name),
                "{name} is not a File command"
            );
        }
        // Auto Actions never record leaving Sue: a played action that
        // quits would end the session it runs in.
        assert!(!RECORDABLE.contains(&"app.quit"));
    }

    #[test]
    fn the_names_0_0_75_saved_are_all_still_here() {
        // Command names are saved data (shortcut settings, Auto Actions,
        // custom touch keys): none of these may go without a migration.
        let names: Vec<&str> = COMMANDS.iter().map(|command| command.name).collect();
        for name in [
            "file.start_page",
            "file.new",
            "file.new_clipboard",
            "file.open",
            "file.recent.clear",
            "file.close",
            "file.save",
            "file.save_as",
            "file.duplicate.clip",
            "file.export.bmp",
            "file.export.jpg",
            "file.export.png",
            "file.export.tif",
            "file.export.tga",
            "file.export.webp",
            "file.export.psb",
            "file.export.psd",
            "file.export.jxl",
            "file.revert",
            "file.place_image",
            "file.import.image",
            "file.import.layers",
            "file.import.batch",
            "file.import.exposure_sheet",
            "file.import.pattern",
            "file.import.vector",
            "file.import.audio",
            "file.import.movie",
            "file.import.3d",
            "file.export.gif",
            "file.export.apng",
            "file.export.webp_animation",
            "file.export.exposure_sheet",
            "file.export.movie",
            "file.export.sequence",
            "file.export.cels",
            "file.export.batch",
            "file.export.pdf",
            "file.export.epub",
            "file.export.webtoon",
            "file.export.vectors",
            "file.export.layer_comps",
            "file.timelapse.record",
            "file.timelapse.export",
            "file.print_settings",
            "file.print",
            "file.preferences",
            "file.shortcuts",
            "file.modifiers",
            "file.command_bar",
            "file.pressure",
            "file.leave",
            "app.quit",
            "file.recent.open.",
        ] {
            assert!(names.contains(&name), "{name} is gone");
        }
    }

    #[test]
    fn the_commands_of_files_in_sue_paint_are_in_the_file_menu() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let menus = crate::menus::menus();
        for (name, label) in [
            ("file.duplicate.gif", ".gif (GIF)..."),
            ("file.duplicate.qoi", ".qoi (QOI)..."),
            ("file.duplicate.ico", ".ico (Icon)..."),
            ("file.duplicate.ppm", ".ppm (Portable Pixmap)..."),
            ("file.export.exr", ".exr (OpenEXR)..."),
            ("file.export.audio", "Audio..."),
            ("file.batch_convert", "Batch Convert Pictures..."),
            ("file.show_in_folder", "Show in Folder"),
            ("file.preflight", "Preflight..."),
            ("file.export.fanzine", "Fanzine Printing Data..."),
        ] {
            assert_eq!(
                crate::menus::label_of(&menus, name),
                Some(label),
                "{name} is in the File menu"
            );
        }
    }

    #[test]
    fn save_duplicate_and_export_single_layer_offer_the_same_formats() {
        // Both write the canvas flattened through the export settings
        // dialog, so GIF, QOI, ICO and PPM are under both.
        use sue_wm::MenuItem;
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let menus = crate::menus::menus();
        let commands_of = |label: &str| -> Vec<String> {
            let found = menus[0].items.iter().find_map(|item| match item {
                MenuItem::Sub {
                    label: found,
                    items,
                    ..
                } if found == label => Some(items),
                _ => None,
            });
            found
                .unwrap_or_else(|| panic!("{label} is in the File menu"))
                .iter()
                .filter_map(|item| match item {
                    MenuItem::Action { command, .. } => Some(command.clone()),
                    _ => None,
                })
                .collect()
        };
        let duplicate = commands_of(&tr!("save-duplicate"));
        let single = commands_of(&tr!("export-single-layer"));
        for name in [
            "file.duplicate.gif",
            "file.duplicate.qoi",
            "file.duplicate.ico",
            "file.duplicate.ppm",
            "file.export.exr",
        ] {
            assert!(duplicate.iter().any(|found| found == name), "{name}");
            assert!(single.iter().any(|found| found == name), "{name}");
        }
    }

    #[test]
    fn the_flat_exports_write_the_format_their_name_ends_in() {
        for name in [
            "file.export.bmp",
            "file.export.jpg",
            "file.export.png",
            "file.export.tif",
            "file.export.tga",
            "file.export.webp",
            "file.export.jxl",
            "file.export.exr",
            "file.duplicate.gif",
            "file.duplicate.qoi",
            "file.duplicate.ico",
            "file.duplicate.ppm",
        ] {
            let extension = name.rsplit('.').next().unwrap_or_default();
            assert!(
                sue_io::PICTURE_SAVE_TYPES
                    .iter()
                    .any(|(_, extensions)| extensions.contains(&extension)),
                "{name}: Sue does not save .{extension}"
            );
        }
    }
}
