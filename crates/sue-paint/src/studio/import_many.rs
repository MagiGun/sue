//! Several pictures brought in at once (chosen together in the file
//! dialog, or dropped together on a canvas), and layers that come to be
//! cels of an animation folder: they show on its timeline at once.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::Ui;
use sue_core::{EntityId, NodeId};
use sue_wm::ui::radio;
use sue_wm::{AppletContext, Theme};

use super::SuePaint;
use crate::anim;
use crate::commands::fold_since;
use crate::dialogs::{Dialog, Outcome};

/// What several pictures become.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImportAs {
    /// A layer each, on the canvas open now.
    Layers,
    /// A cel each, in a new animation folder, one frame after another.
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
fn read_cel(path: &Path) -> Result<(String, sue_core::RasterTile2D), String> {
    let file = path
        .file_name()
        .map(|file| file.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = sue_platform::fs::read(path).map_err(|error| {
        let why = crate::why(&error);
        tr!("cannot-read", path = path.display(), error = why)
    })?;
    let (_, pixels) = super::files::read_pixels(path, &file, &bytes)?;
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
            many.how = choice;
        }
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
        let mut many = ImportMany {
            paths,
            how: ImportAs::Layers,
            at,
        };
        many.paths.sort_by(|a, b| natural_order(a, b));
        many.paths.dedup();
        if self.picture().is_none() {
            many.how = ImportAs::Canvases;
            self.import_many_ok(cx, &many);
        } else {
            self.dialog = Some(Dialog::ImportMany(many));
        }
    }

    /// One more picture of a drop of several: it joins the pictures the
    /// dialog already asks about, in its place by name.
    pub(crate) fn add_to_import_many(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if let Some(Dialog::ImportMany(many)) = &mut self.dialog {
            if !many.paths.iter().any(|known| known == path) {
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

    /// Brings the pictures in as the dialog says. The layers, and the
    /// frames with their folder, are one undo step.
    pub(crate) fn import_many_ok(&mut self, cx: &mut AppletContext<'_>, many: &ImportMany) {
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
        let before = self.unkeyed_cels(&cx.world.arena);
        let (mark, recorded) = (cx.history.cursor(), cx.history.len());
        if many.how == ImportAs::Layers {
            for path in &many.paths {
                self.open_picked_at(cx, path, true, many.at);
            }
            fold_since(cx, mark, label);
            self.cel_new_layers(cx, before.as_deref(), recorded);
            return;
        }
        let loaded: Result<Vec<_>, String> = many.paths.iter().map(|path| read_cel(path)).collect();
        let cels = match loaded {
            Ok(cels) => cels,
            Err(message) => return cx.fail(message),
        };
        // Name the folder after the first picture, minus its frame number.
        let folder = cels
            .first()
            .map(|(stem, _)| {
                let numbering = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '_' | '-' | '.');
                stem.trim_end_matches(numbering).to_owned()
            })
            .filter(|base| !base.is_empty())
            .unwrap_or_else(|| tr!("imported"));
        let below = self.doc().and_then(|doc| doc.layer);
        let built = anim::import_cels(&cx.world.arena, picture, below, &folder, cels, 12.0, &label);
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
        // The new frames should be seen: open the timeline on their track.
        self.panels = super::Panels {
            timeline: true,
            ..self.panels
        };
        self.focus_track(row, None);
        self.last_dir = many
            .paths
            .first()
            .and_then(|first| first.parent())
            .map(Path::to_path_buf)
            .or(self.last_dir.take());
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
            *frame += 1;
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
        let keyed = anim::timeline(&cx.world.arena, picture).and_then(|sequence| {
            let row = anim::track_for_layer(&cx.world.arena, sequence, placed)?;
            let length = anim::length(&cx.world.arena, picture).max(frame + 1);
            Some((
                row,
                anim::assign(sequence, row, frame, Some(placed), picture, length),
            ))
        });
        if let Some((row, changed)) = keyed {
            Self::apply(cx, anim::set(picture, changed, &label));
            self.focus_track(row, Some(placed));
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
}
