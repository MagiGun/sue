//! Exposure sheet editing and timing exchange.

mod grid;

use std::io::Read;
use std::path::Path;

use sue_core::EntityId;
use sue_model::SequenceEdit;
use sue_platform::write_atomic;
use sue_wm::AppletContext;

use crate::anim;
use crate::studio::SuePaint;

impl SuePaint {
    /// The exposure sheet (Clip Studio Paint EX's timesheet): a row for
    /// each frame and a column for each animation folder, each cell what
    /// that folder shows from that frame. Select a cel, blank or hold
    /// from a cell menu, or choose a frame by its number.
    pub(crate) fn exposure_ui(
        &mut self,
        ui: &mut egui::Ui,
        cx: &mut AppletContext<'_>,
        theme: &sue_wm::Theme,
    ) -> crate::dialogs::Outcome {
        use crate::dialogs::Outcome;

        let Some((picture, sequence, length)) = self.current_timeline(&cx.world.arena) else {
            return Outcome::Cancel;
        };
        let grid = grid::Grid {
            arena: &cx.world.arena,
            picture,
            sequence,
            length,
            now: self.doc().map_or(0, |doc| doc.frame),
        };
        let grid::Choice {
            close,
            seek: go,
            change: wanted,
        } = grid.show(ui, theme);
        if let Some((track, frame, content)) = wanted
            && anim::editing::range::editable(&cx.world.arena, &sequence.tracks[track])
        {
            let changed = match content {
                Some(cel) => anim::assign(sequence, track, frame, cel, picture, length),
                None => anim::unassign(sequence, track, frame, length),
            };
            if let Some(edit) =
                SequenceEdit::between(picture, tr!("exposure-sheet"), sequence, &changed)
            {
                Self::apply(cx, edit);
            }
            self.pick_timing(&cx.world.arena, track, frame, false);
        }
        if let Some(frame) = go {
            self.go_to_frame(&cx.world.arena, i64::from(frame));
        }
        if close {
            Outcome::Cancel
        } else {
            Outcome::Open
        }
    }

    /// Writes cel timing in the selected format.
    pub(crate) fn export_exposure_sheet(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        let arena = &cx.world.arena;
        let (bytes, omitted) =
            match anim::SheetFormat::of(path).and_then(|f| f.encode(arena, picture)) {
                Ok(bytes) => bytes,
                Err(error) => {
                    cx.fail(error);
                    return;
                }
            };
        let length = anim::length(arena, picture);
        match write_atomic(path, &bytes) {
            Ok(()) if omitted > 0 => cx.saved(path, tr!("xdts-omitted", count = omitted)),
            Ok(()) => cx.saved(path, tr!("frames-count", count = length)),
            Err(error) => cx.fail(tr!("cannot-export", error = crate::why(&error))),
        }
    }

    /// Validate the whole sheet before committing any folder's keys.
    pub(crate) fn import_exposure_sheet(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        let format = match anim::SheetFormat::of(path) {
            Ok(format) => format,
            Err(error) => return cx.fail(error),
        };
        let mut bytes = Vec::new();
        if let Err(error) = sue_platform::fs::open(path)
            .and_then(|file| file.take(format.limit() as u64 + 1).read_to_end(&mut bytes))
        {
            cx.fail(error.to_string());
            return;
        }
        match format.decode(&cx.world.arena, picture, &bytes) {
            Ok(Some(edit)) => {
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc()
                {
                    self.go_to_frame(&cx.world.arena, i64::from(doc.frame));
                }
            }
            Ok(None) => cx.notify(tr!("exposure-csv-unchanged")),
            Err(error) => cx.fail(error),
        }
    }
}
