//! Several pictures brought in at once (chosen together in the file
//! dialog, or dropped together on a canvas), and layers that come to be
//! cels of an animation folder: they show on its timeline at once.

mod scan;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::Ui;
use sue_core::{EntityId, NodeId};
use sue_wm::ui::{checkbox, form_grid, number_field, radio};
use sue_wm::{AppletContext, Theme};

use super::SuePaint;
use super::files::openexr::{Exposure, Reading};
use crate::anim;
use crate::commands::fold_since;
use crate::dialogs::{Dialog, Outcome};

/// Photoshop stores the bottom of a folder first. Its members become
/// one folder cel when the matching top arrives. A merged image has one.
pub(super) fn psd_cels(psd: &sue_io::psd::Psd) -> usize {
    use sue_io::psd::PsdKind;
    let mut count = 0;
    let mut folders = Vec::new();
    for layer in &psd.layers {
        match layer.kind {
            PsdKind::FolderEnd => folders.push(count),
            PsdKind::FolderOpen { .. } => count = folders.pop().unwrap_or(count) + 1,
            PsdKind::Pixels => count += 1,
        }
    }
    count.max(1)
}

/// What several pictures become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportAs {
    /// A layer each, on the canvas open now.
    Layers,
    /// A frame each, in a new animation folder, optionally holding repeats.
    Frames,
    /// A canvas each.
    Canvases,
}

/// Import Pictures: the files, in the order they come in, and what they
/// become.
#[derive(Clone, Debug)]
pub(crate) struct ImportMany {
    pub paths: Vec<PathBuf>,
    pub how: ImportAs,
    /// Drop location in picture pixels when placed as layers.
    pub at: Option<egui::Pos2>,
    /// Only Frames uses these. Existing timelines keep their frame rate.
    pub timing: anim::SequenceTiming,
    pub new_timeline: bool,
    /// Asked when there is OpenEXR with light above white.
    pub exposure: Option<Exposure>,
    /// More pictures came since that was looked for.
    more: bool,
    scan: scan::Scan,
}

impl ImportMany {
    fn exposure(&self) -> f32 {
        self.exposure
            .as_ref()
            .map_or(0.0, |asked| asked.value as f32)
    }

    /// Dropped pictures come one after another. The exposure is looked for
    /// once they are all here.
    pub(super) fn look(&mut self) {
        if std::mem::take(&mut self.more) && self.exposure.is_none() {
            self.exposure = Exposure::of_run(&self.paths);
        }
    }
}

/// File names in the order people count them: `img2` before `img10`,
/// whatever the case of the letters.
pub(crate) fn natural_order(a: &Path, b: &Path) -> Ordering {
    fn folded_name(path: &Path) -> String {
        path.file_name()
            .map_or_else(String::new, |file| file.to_string_lossy().to_lowercase())
    }
    // Equal names (in different folders) fall back to the full paths.
    natural(&folded_name(a), &folded_name(b)).then_with(|| a.cmp(b))
}

pub(crate) fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    let digits = |from: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        let mut run = String::new();
        while let Some(digit) = from.peek().copied().filter(char::is_ascii_digit) {
            run.push(digit);
            from.next();
        }
        run
    };
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                // A run of digits counts as its number.
                let (x, y) = (digits(&mut a), digits(&mut b));
                let (bare_x, bare_y) = (x.trim_start_matches('0'), y.trim_start_matches('0'));
                let order = bare_x
                    .len()
                    .cmp(&bare_y.len())
                    .then_with(|| bare_x.cmp(bare_y))
                    .then_with(|| x.len().cmp(&y.len()));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

/// One picture for Import Pictures as frames: the name it gives its cel
/// (the file name without extension) and its pixels.
///
/// `exposure`, in stops, is for OpenEXR alone.
///
/// # Errors
/// Returns the file or decoder error if the picture cannot be read.
pub fn read_cel(path: &Path, exposure: f32) -> Result<(String, sue_core::RasterTile2D), String> {
    let file = path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = sue_platform::fs::read(path).map_err(|error| {
        let why = crate::why(&error);
        tr!("cannot-read", path = path.display(), error = why)
    })?;
    let (_, pixels) = super::files::read_pixels(path, &file, &bytes, exposure)?;
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned());
    Ok((stem.unwrap_or(file), pixels))
}

/// The dialog's body: how many pictures, and the three ways in.
pub(crate) fn import_many_ui(ui: &mut Ui, many: &mut ImportMany, theme: &Theme) -> Outcome {
    crate::dialogs::note(
        ui,
        &tr!("import-pictures-count", count = many.paths.len()),
        theme,
    );
    let choices = [
        (ImportAs::Layers, tr!("import-pictures-as-layers")),
        (ImportAs::Frames, tr!("import-pictures-as-frames")),
        (ImportAs::Canvases, tr!("import-pictures-as-canvases")),
    ];
    for (slot, (choice, label)) in choices.into_iter().enumerate() {
        let on = many.how == choice;
        if radio(("sue-paint-import-many", slot), &label, on)
            .show(ui, theme)
            .clicked()
        {
            if many.how != choice {
                many.scan.invalidate();
            }
            many.how = choice;
        }
    }
    many.look();
    let exposure = many.exposure();
    if let Some(asked) = &mut many.exposure
        && asked.show(ui, theme)
    {
        many.scan.invalidate();
    }
    if many.how == ImportAs::Frames {
        let hold = &mut many.timing.hold_identical;
        if checkbox("import-hold", &tr!("import-pictures-hold-identical"), *hold)
            .show(ui, theme)
            .clicked()
        {
            *hold = !*hold;
        }
        if many.new_timeline {
            form_grid(ui, "import-frame-options", theme, |grid| {
                grid.row(&tr!("form-frame-rate"), |ui| {
                    number_field("import-frame-rate", &mut many.timing.new_fps)
                        .range(1.0..=120.0)
                        .decimals(0)
                        .suffix(&tr!("fps"))
                        .show(ui, theme);
                });
            });
        }
        return many.scan.show(ui, &many.paths, exposure, theme);
    }
    Outcome::Open
}

impl SuePaint {
    /// Several pictures came in together: with a canvas open, asks what
    /// they become; with none, each opens as a canvas.
    pub(crate) fn ask_import_many(&mut self, cx: &mut AppletContext<'_>, paths: Vec<PathBuf>) {
        self.ask_place_many(cx, paths, None);
    }

    pub(crate) fn ask_place_many(
        &mut self,
        cx: &mut AppletContext<'_>,
        paths: Vec<PathBuf>,
        at: Option<egui::Pos2>,
    ) {
        let mut many = self.several(cx, paths, at);
        if self.picture().is_none() {
            many.how = ImportAs::Canvases;
            self.import_many_ok(cx, &many);
        } else {
            self.dialog = Some(Dialog::ImportMany(many));
        }
    }

    /// Import image as separate layers: the pictures chosen, a layer each,
    /// in the order of their names, as one step.
    pub(crate) fn import_layers(&mut self, cx: &mut AppletContext<'_>, paths: Vec<PathBuf>) {
        let many = self.several(cx, paths, None);
        if many.exposure.is_some() {
            self.dialog = Some(Dialog::ImportMany(many));
        } else {
            self.import_many_ok(cx, &many);
        }
    }

    fn several(
        &self,
        cx: &AppletContext<'_>,
        mut paths: Vec<PathBuf>,
        at: Option<egui::Pos2>,
    ) -> ImportMany {
        paths.sort_by(|a, b| natural_order(a, b));
        paths.dedup();
        ImportMany {
            exposure: Exposure::of_run(&paths),
            more: false,
            paths,
            how: ImportAs::Layers,
            at,
            timing: anim::SequenceTiming::default(),
            scan: scan::Scan::new(
                self.picture()
                    .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
                    .and_then(sue_model::picture::size)
                    .unwrap_or_default(),
            ),
            new_timeline: self
                .picture()
                .is_some_and(|picture| anim::timeline(&cx.world.arena, picture).is_none()),
        }
    }

    /// One more picture of a drop of several: it joins the pictures the
    /// dialog already asks about, in its place by name.
    pub(crate) fn add_to_import_many(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if let Some(Dialog::ImportMany(many)) = &mut self.dialog {
            if !many.paths.iter().any(|known| known == path) {
                many.scan.invalidate();
                many.more = true;
                many.paths.push(path.to_path_buf());
                many.paths.sort_by(|a, b| natural_order(a, b));
            }
        } else {
            let at = self
                .chrome
                .landing
                .or_else(|| self.placement_point(cx, None, self.viewport));
            self.ask_place_many(cx, vec![path.to_path_buf()], at);
        }
    }

    /// Multiple layered files can reach further along a row than their
    /// file count suggests. Only inspect them in advance when a protected
    /// exposure lies ahead. Placed files always land as single layers.
    fn import_run_editable(
        &self,
        arena: &sue_core::Arena,
        picture: EntityId,
        many: &ImportMany,
    ) -> bool {
        let layered =
            |path: &Path| super::has_extension(path, &["psd", "psb", "clip", "aseprite", "ase"]);
        if many.at.is_some() || !many.paths.iter().any(|path| layered(path)) {
            return self.layer_import_editable(arena, many.paths.len());
        }
        let folder = if many
            .paths
            .first()
            .is_some_and(|path| super::has_extension(path, &["psd", "psb", "aseprite", "ase"]))
        {
            self.layer()
                .and_then(|layer| crate::doc::folder_of(arena, layer))
        } else {
            crate::doc::landing(arena, picture, self.layer(), 0).1
        };
        if !self.landing_editable(arena, folder, many.paths.len()) {
            return false;
        }
        if many.paths.len() == 1
            || self.landing_editable(arena, folder, anim::length(arena, picture) as usize)
        {
            return true;
        }
        let mut count = many.paths.len();
        for path in many.paths.iter().filter(|path| layered(path)) {
            let Some(bytes) = sue_platform::fs::image_drop::bytes(path)
                .or_else(|| sue_platform::fs::read(path).ok().map(std::sync::Arc::new))
            else {
                continue;
            };
            let layers = if bytes.starts_with(b"8BPS") {
                sue_io::psd::decode_psd(&bytes).map(|psd| psd_cels(&psd))
            } else if sue_io::ase::sniff(&bytes) {
                sue_io::ase::read(&bytes).map(|ase| psd_cels(&ase.still(0)))
            } else {
                crate::clip_io::read_for_editing(&bytes).map(|doc| doc.root.children.len())
            };
            count = count.saturating_add(layers.unwrap_or(1).saturating_sub(1));
            if !self.landing_editable(arena, folder, count) {
                return false;
            }
        }
        true
    }

    /// Brings the pictures in as the dialog says. The layers, and the
    /// frames with their folder, are one undo step.
    pub(crate) fn import_many_ok(&mut self, cx: &mut AppletContext<'_>, many: &ImportMany) {
        // Without a canvas nothing has been asked yet.
        self.files.exr = self.picture().map(|_| Reading {
            exposure: many.exposure(),
            flat: many.how == ImportAs::Layers,
        });
        self.bring_in_many(cx, many);
        self.files.exr = None;
    }

    fn bring_in_many(&mut self, cx: &mut AppletContext<'_>, many: &ImportMany) {
        let picture = match (many.how, self.picture()) {
            (ImportAs::Layers | ImportAs::Frames, Some(picture)) => picture,
            _ => {
                for path in &many.paths {
                    self.open_picked(cx, path, false);
                }
                return;
            }
        };
        let label = tr!("import-pictures", count = many.paths.len());
        if many.how == ImportAs::Layers {
            if !self.import_run_editable(&cx.world.arena, picture, many) {
                return cx.fail(tr!("timeline-import-locked"));
            }
            let before = self.unkeyed_cels(&cx.world.arena);
            let (mark, recorded) = (cx.history.cursor(), cx.history.len());
            for path in &many.paths {
                self.open_picked_at(cx, path, true, many.at);
            }
            fold_since(cx, mark, label);
            self.cel_new_layers(cx, before.as_deref(), recorded);
            return;
        }
        if !self.sequence_import_editable(&cx.world.arena) {
            return cx.fail(tr!("timeline-import-locked"));
        }
        // Name the folder after the first picture, minus its frame number.
        let folder = many
            .paths
            .first()
            .and_then(|first| first.file_stem())
            .map(|stem| {
                let numbering = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '_' | '-' | '.');
                stem.to_string_lossy()
                    .trim_end_matches(numbering)
                    .to_owned()
            })
            .filter(|base| !base.is_empty())
            .unwrap_or_else(|| tr!("imported"));
        let below = self.doc().and_then(|doc| doc.layer);
        let size = cx
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size);
        let built = match many.scan.checked(many.paths.len(), size) {
            Ok(None) => anim::import_sequence(
                &cx.world.arena,
                picture,
                below,
                &folder,
                many.paths
                    .iter()
                    .map(|path| read_cel(path, many.exposure())),
                many.timing,
                &label,
            ),
            Ok(Some(review)) => anim::import_sequence(
                &cx.world.arena,
                picture,
                below,
                &folder,
                review.pictures(),
                many.timing,
                &tr!(
                    "import-pictures",
                    count = many.paths.len() - review.rejected
                ),
            ),
            Err(error) => return cx.fail(error),
        };
        let (edit, row) = match built {
            Ok(done) => done,
            Err(error) => {
                let why = crate::why(&error);
                return cx.fail(tr!("cannot-import", name = folder, error = why));
            }
        };
        if !Self::apply(cx, edit) {
            return;
        }
        self.show_imported_timeline(&cx.world.arena, picture, Some(row));
        self.last_dir = many
            .paths
            .first()
            .and_then(|first| first.parent())
            .map(Path::to_path_buf)
            .or(self.last_dir.take());
    }

    /// Start a newly opened timeline at the playback range. An added
    /// sequence starts at zero. Select a drawing in the exposed cel,
    /// without unhiding folders or drawing into another exposure.
    pub(super) fn show_imported_timeline(
        &mut self,
        arena: &sue_core::Arena,
        picture: EntityId,
        added: Option<usize>,
    ) {
        let Some(sequence) = anim::timeline(arena, picture) else {
            return;
        };
        let frame = if added.is_some() {
            0
        } else {
            anim::setup::Settings::of(arena, picture)
                .range(anim::length(arena, picture))
                .0
        };
        self.show_timeline();
        let drawable = |mut layer| {
            for _ in 0..=65 {
                let Ok(entity) = arena.get_by_id(layer) else {
                    return false;
                };
                if !sue_model::picture::LayerStyle::of(entity).visible
                    || sue_model::picture::is_locked(entity)
                {
                    return false;
                }
                let Some(parent) = crate::doc::folder_of(arena, layer) else {
                    return true;
                };
                layer = parent;
            }
            false
        };
        let exposed = |index: usize| {
            let row = sequence.tracks.get(index)?;
            let cel = anim::cel_at(row, sequence.rate, frame)?;
            if !drawable(cel) {
                return None;
            }
            let picked = if crate::doc::is_folder(arena, cel) {
                crate::doc::members(arena, picture, cel)
                    .into_iter()
                    .rev()
                    .find(|id| !crate::doc::is_folder(arena, *id) && drawable(*id))?
            } else {
                cel
            };
            Some((index, picked))
        };
        let choice = match added {
            Some(index) => exposed(index),
            None => anim::folders(sequence).into_iter().find_map(exposed),
        };
        if let Some((row, layer)) = choice {
            self.focus_track(row, Some(layer));
            if let Some(doc) = self.doc_mut() {
                doc.mask_edit = false;
            }
        }
        if let Some(doc) = self.doc_mut() {
            doc.frame = frame;
        }
    }

    /// Makes `row` the current timeline track and, when given, `layer`
    /// the only current layer.
    fn focus_track(&mut self, row: usize, layer: Option<EntityId>) {
        let Some(doc) = self.doc_mut() else {
            return;
        };
        doc.track = row;
        if let Some(only) = layer {
            doc.layer = Some(only);
            doc.picked.clear();
        }
    }

    /// The cels (layers right in an animation folder) no key of their
    /// folder's track shows, bottom first; `None` without a timeline.
    pub(crate) fn unkeyed_cels(&self, arena: &sue_core::Arena) -> Option<Vec<EntityId>> {
        let picture = self.picture()?;
        let sequence = anim::timeline(arena, picture)?;
        let mut loose = Vec::new();
        for index in anim::folders(sequence) {
            let track = &sequence.tracks[index];
            let Some(folder) = anim::track_folder(track) else {
                continue;
            };
            let shown: std::collections::HashSet<EntityId> = anim::keys(track, sequence.rate)
                .into_iter()
                .filter_map(|(_, cel)| cel)
                .collect();
            loose.extend(
                anim::cels(arena, picture, folder)
                    .into_iter()
                    .filter(|cel| !shown.contains(cel)),
            );
        }
        Some(loose)
    }

    /// A layer that just came to be in an animation folder (imported or
    /// dragged there; one made or pasted there stays a layer to draw on
    /// until Specify Cels puts it on a frame) shows on the timeline at once: it gets
    /// a key at the frame shown, several one frame after another, in the
    /// undo step that put it there. `before` is what
    /// [`Self::unkeyed_cels`] said before that step and `recorded` how
    /// many steps the history held: cels that had no key before keep
    /// none, and nothing is done unless a step was added.
    pub(crate) fn cel_new_layers(
        &mut self,
        cx: &mut AppletContext<'_>,
        before: Option<&[EntityId]>,
        recorded: usize,
    ) {
        let (Some(before), Some(picture)) = (before, self.picture()) else {
            return;
        };
        let step_added = cx.history.len() != recorded;
        if !step_added {
            return;
        }
        let Some(sequence) = anim::timeline(&cx.world.arena, picture).cloned() else {
            return;
        };
        let fresh: Vec<EntityId> = self
            .unkeyed_cels(&cx.world.arena)
            .into_iter()
            .flatten()
            .filter(|cel| !before.contains(cel))
            .collect();
        if fresh.is_empty() {
            return;
        }
        // Each track's new cels go on consecutive frames from the one shown.
        let start = self.doc().map_or(0, |doc| doc.frame);
        let mut cursor: HashMap<usize, u32> = HashMap::new();
        let mut keys: Vec<(usize, u32, EntityId)> = Vec::new();
        for cel in fresh {
            let Some(row) = anim::track_for_layer(&cx.world.arena, &sequence, cel) else {
                continue;
            };
            let frame = cursor.entry(row).or_insert(start);
            keys.push((row, *frame, cel));
            *frame = frame.saturating_add(1);
        }
        if !keys
            .iter()
            .all(|&(row, frame, cel)| self.cel_placement_editable(&cx.world.arena, row, frame, cel))
        {
            return cx.fail(tr!("timeline-locked-rows"));
        }
        let old_length = anim::length(&cx.world.arena, picture);
        let new_length = keys
            .iter()
            .map(|&(_, frame, _)| frame + 1)
            .max()
            .map_or(old_length, |end| end.max(old_length));
        let keyed = keys
            .into_iter()
            .fold(sequence.clone(), |seq, (row, frame, cel)| {
                anim::assign(&seq, row, frame, Some(cel), picture, new_length)
            });
        if keyed == sequence {
            return;
        }
        // Join the step that brought the layers in, under its own name.
        let newest = cx.history.cursor();
        let Some(mark) = cx.history.parent(newest) else {
            return;
        };
        let label = cx.history.label(newest).unwrap_or_default().to_owned();
        let edit = if new_length > old_length {
            anim::set(picture, keyed, &label).then(sue_core::txn::SetProperty::new(
                picture,
                anim::LENGTH,
                i64::from(new_length),
            ))
        } else {
            anim::set(picture, keyed, &label)
        };
        if !Self::apply(cx, edit) {
            return;
        }
        fold_since(cx, mark, label);
    }

    /// Place Layer Here: `layer` shows on `track` from `frame` on. A
    /// layer from outside the track's animation folder goes into it
    /// first (as its top cel), all in one undo step.
    pub(crate) fn place_layer_on_cel(
        &mut self,
        cx: &mut AppletContext<'_>,
        track: usize,
        frame: u32,
        placed: EntityId,
    ) {
        let mark: NodeId = cx.history.cursor();
        let (Some(picture), label) = (self.picture(), tr!("place-layer-here")) else {
            return;
        };
        let Some(sequence) = anim::timeline(&cx.world.arena, picture) else {
            return;
        };
        if !self.cel_placement_editable(&cx.world.arena, track, frame, placed) {
            return cx.fail(tr!("timeline-locked-rows"));
        }
        // A layer from elsewhere first moves into the track's folder.
        if !anim::may_show(&cx.world.arena, sequence, track, placed) {
            let folder = sequence.tracks.get(track).and_then(anim::track_folder);
            let Some(moved) = folder
                .and_then(|folder| anim::drop_layer(&cx.world.arena, picture, placed, folder))
            else {
                return cx.fail(tr!("only-cels-of-this-animation-folder"));
            };
            if !Self::apply(cx, moved) {
                return;
            }
        }
        if let Some(sequence) = anim::timeline(&cx.world.arena, picture) {
            let length = anim::length(&cx.world.arena, picture).max(frame + 1);
            let changed = anim::assign(sequence, track, frame, Some(placed), picture, length);
            Self::apply(cx, anim::set(picture, changed, &label));
            self.focus_track(track, Some(placed));
        }
        fold_since(cx, mark, label);
        self.go_to_frame(&cx.world.arena, i64::from(frame));
    }

    /// A layer dragged from the Layer palette and let go at `at`: over a
    /// frame of an animation folder's row of the timeline it is placed
    /// there. `false` when `at` is not over such a frame.
    pub(crate) fn place_dropped(
        &mut self,
        dragged: EntityId,
        at: egui::Pos2,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let Some((track, frame)) = self.anim_ui.cel_frame_at(at) else {
            return false;
        };
        self.place_layer_on_cel(cx, track, frame, dragged);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::natural_order;
    use std::path::PathBuf;

    /// Import image as separate layers: the pictures picked together are a
    /// layer each, the last by name on top, and one undo takes them away.
    #[test]
    fn pictures_picked_together_are_a_layer_each_in_one_step() {
        use sue_core::{PixelFormat, RasterTile2D};
        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let names = |cx: &sue_wm::AppletContext<'_>| -> Vec<String> {
                let layers = crate::doc::layers(&cx.world.arena, picture);
                layers.into_iter().map(|layer| layer.name).collect()
            };
            let before = names(cx);
            let png =
                sue_io::encode_png(&RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap()).unwrap();
            let dir = std::env::temp_dir().join(format!("sue-import-layers-{picture}"));
            std::fs::create_dir_all(&dir).unwrap();
            let paths: Vec<PathBuf> = ["part10.png", "part9.png", "part1.png"]
                .iter()
                .map(|name| dir.join(name))
                .collect();
            for path in &paths {
                std::fs::write(path, &png).unwrap();
            }
            paint.import_layers(cx, paths);
            assert!(paint.dialog.is_none(), "it asks nothing");
            let mut after = before.clone();
            after.extend(["part1", "part9", "part10"].map(str::to_owned));
            assert_eq!(names(cx), after);
            assert!(cx.undo(false).unwrap());
            assert_eq!(names(cx), before);
            std::fs::remove_dir_all(&dir).unwrap();
        });
    }

    #[test]
    fn file_exchange_focuses_the_exposed_cel_after_import() {
        use crate::{anim, doc};
        use sue_core::{Arena, ReversibleTransaction};
        let mut arena = Arena::new();
        let (mut edit, pic) = doc::create(&doc::NewPicture {
            width: 6,
            height: 6,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        anim::new_timeline(&arena, pic, 24, 12)
            .apply(&mut arena)
            .unwrap();
        let folder = anim::track_folder(&anim::timeline(&arena, pic).unwrap().tracks[0]).unwrap();
        let (mut first, a) = anim::new_cel(&arena, pic, folder, 0).unwrap();
        first.apply(&mut arena).unwrap();
        let (mut next, b) = anim::new_cel(&arena, pic, folder, 6).unwrap();
        next.apply(&mut arena).unwrap();
        doc::set(pic, anim::setup::PLAY_START, 8_i64)
            .apply(&mut arena)
            .unwrap();
        let mut paint = super::SuePaint::default();
        paint.activate(&arena, pic);
        paint.timeline_on = false;
        paint.panels.timeline = false;
        paint.show_imported_timeline(&arena, pic, None);
        assert!(paint.timeline_on && paint.panels.timeline);
        assert_eq!(paint.doc().unwrap().frame, 8);
        assert_eq!(paint.layer(), Some(b));
        paint.show_imported_timeline(&arena, pic, Some(0));
        assert_eq!(paint.doc().unwrap().frame, 0);
        assert_eq!(paint.layer(), Some(a));
        assert_eq!(paint.editing_cel(&arena), Some(a));
    }

    #[test]
    #[ignore = "set SUE_CLIP_TUTORIAL to the 24 fps CSP animation"]
    fn local_native_tutorial_timing_and_render() {
        use crate::{anim, clip_io, composite};
        use sue_core::{Arena, ReversibleTransaction};
        let path = std::env::var_os("SUE_CLIP_TUTORIAL").unwrap();
        let bytes = std::fs::read(path).unwrap();
        let mut arena = Arena::new();
        let (mut edit, pic, report) = clip_io::open(&bytes, "Study", "Open").unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = anim::timeline(&arena, pic).unwrap();
        assert_eq!(sequence.rate.as_f64(), 24.);
        let n = anim::length(&arena, pic);
        assert_eq!(n, 72);
        assert_eq!(anim::setup::Settings::of(&arena, pic).range(n), (0, 35));
        let folders = anim::folders(sequence);
        assert_eq!(folders.len(), 4);
        let mut assignments = 0;
        for index in folders {
            let row = &sequence.tracks[index];
            let short = match row.name.as_str() {
                "A" => false,
                "A_clean" | "A_clean Copy" | "A_clean Copy 2" => true,
                other => panic!("Unexpected animation folder {other}"),
            };
            let starts = if short {
                vec![0, 6, 9, 12, 15, 17, 20, 23]
            } else {
                vec![0, 12, 17, 23]
            };
            let keys = anim::keys(row, sequence.rate);
            assert_eq!(
                keys.iter()
                    .filter_map(|(frame, id)| id.map(|_| *frame))
                    .collect::<Vec<_>>(),
                starts
            );
            assert_eq!(anim::cel_at(row, sequence.rate, 36).is_none(), short);
            for (i, &frame) in starts.iter().enumerate() {
                let id = anim::cel_at(row, sequence.rate, frame).unwrap();
                assert_eq!(arena.get_by_id(id).unwrap().name(), (i + 1).to_string());
                assignments += 1;
            }
        }
        assert_eq!(assignments, 28);
        let view = anim::frame_view(&arena, pic, 0, None, None).unwrap();
        let drawn = composite::flatten_view(
            &arena,
            pic,
            composite::RenderOptions {
                paper: true,
                drafts: false,
            },
            Some(&view),
        )
        .unwrap();
        let (poster, _) =
            sue_io::clip::canvas_preview(&mut std::io::Cursor::new(&bytes), || false).unwrap();
        let pixels = drawn.bytes().unwrap();
        assert_eq!(pixels.len(), poster.rgba.len());
        let mut different = 0_u64;
        let mut foreground = 0_u64;
        let mut same_ink = 0_u64;
        for (p, q) in pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(poster.rgba.as_chunks::<4>().0)
        {
            let ink = |b: &[u8]| b[3] > 24 && b[..3].iter().any(|&c| c < 240);
            let delta = p.iter().zip(q).any(|(a, b)| a.abs_diff(*b) > 2);
            different += u64::from(delta);
            if ink(q) {
                foreground += 1;
                same_ink += u64::from(ink(p));
            }
        }
        eprintln!(
            "Native project {assignments} assignments. Poster pixels differing by 3+ levels {different}. Same ink {same_ink} of {foreground}. {}",
            report.summary()
        );
        assert!(foreground > 20_000);
        assert_eq!(same_ink, foreground);
        assert_eq!(different, 0);
        edit.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(pic).is_err());
        edit.apply(&mut arena).unwrap();
        assert_eq!(anim::length(&arena, pic), 72);
    }

    #[test]
    fn file_names_sort_the_way_people_count() {
        let mut names: Vec<PathBuf> = ["img10.png", "img2.png", "IMG1.png", "img02.png", "a.png"]
            .iter()
            .map(PathBuf::from)
            .collect();
        names.sort_by(|a, b| natural_order(a, b));
        let names: Vec<String> = names
            .iter()
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            ["a.png", "IMG1.png", "img2.png", "img02.png", "img10.png"]
        );
    }

    #[test]
    #[ignore = "set SUE_HOLD_FRAMES to the 36 PNG drawings from the animation tutorial"]
    fn held_png_sequence() {
        use crate::{anim, doc};
        use sue_core::{Arena, ReversibleTransaction};

        let directory = PathBuf::from(std::env::var_os("SUE_HOLD_FRAMES").unwrap());
        let mut paths: Vec<_> = sue_platform::fs::list_dir(&directory, false)
            .unwrap()
            .into_iter()
            .filter(|entry| {
                !entry.is_dir
                    && entry
                        .path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            })
            .map(|entry| entry.path)
            .collect();
        paths.sort_by(|a, b| natural_order(a, b));
        assert_eq!(paths.len(), 36);
        let mut files = paths.iter().map(|path| super::read_cel(path, 0.0));
        let first = files.next().unwrap().unwrap();
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: first.1.width(),
            height: first.1.height(),
            paper: None,
            ..doc::NewPicture::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let (mut edit, row) = anim::import_sequence(
            &arena,
            picture,
            None,
            "Frames",
            std::iter::once(Ok(first)).chain(files),
            anim::SequenceTiming {
                hold_identical: true,
                ..Default::default()
            },
            "Import",
        )
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = anim::timeline(&arena, picture).unwrap();
        let track = &sequence.tracks[row];
        let holds: Vec<_> = track
            .clips()
            .iter()
            .map(|clip| clip.duration.frame(sequence.rate))
            .collect();
        eprintln!(
            "{} frames, {} drawings, holds {holds:?}",
            paths.len(),
            holds.len()
        );
        assert_eq!(holds, [6, 3, 3, 3, 2, 3, 3, 13]);
        assert_eq!(anim::length(&arena, picture), 36);
        // Reopen one PNG at a time. Each frame must show exactly what
        // was decoded for that frame, including colors under zero alpha.
        for (i, path) in paths.iter().enumerate() {
            let (_, source) = super::read_cel(path, 0.0).unwrap();
            let id = anim::cel_at(track, sequence.rate, i as u32).unwrap();
            assert!(doc::raster(&arena, id) == Some(&source), "frame {i}");
        }
    }
}
