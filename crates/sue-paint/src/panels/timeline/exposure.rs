//! Exposure sheet editing and timing exchange.

mod controls;
mod grid;
mod selection;

#[cfg(test)]
mod tests;

use std::io::Read;
use std::path::Path;

use sue_core::EntityId;
use sue_platform::write_atomic;
use sue_wm::AppletContext;

use crate::anim;
use crate::anim::editing::range::sheet::{self, Command};
use crate::studio::SuePaint;
use selection::{Cell, State};

impl SuePaint {
    /// The exposure sheet (Clip Studio Paint EX's timesheet): a row for
    /// each frame and a column for each animation folder, each cell what
    /// that folder shows from that frame. Keep the timeline's selection,
    /// clipboard and editing target in sync with the vertical view.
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
        let tracks = anim::folders(sequence);
        let (now, track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let id = egui::Id::unique(("sheet-pick", picture));
        let frame = ui.ctx().cumulative_frame_nr();
        let mut state = ui
            .data_mut(|data| data.remove_temp::<State>(id))
            .filter(|s| {
                s.seen.saturating_add(1) >= frame
                    && *s.rows().end() < length
                    && *s.columns().end() < tracks.len().max(1)
            })
            .unwrap_or_else(|| {
                let selection = self
                    .anim_ui
                    .selection
                    .as_ref()
                    .filter(|_| self.anim_ui.selection_picture == Some(picture));
                State::open(&tracks, track, now, length, selection)
            });
        state.seen = frame;
        let prior = (state.anchor, state.cursor);
        let grid = grid::Grid {
            arena: &cx.world.arena,
            picture,
            sequence,
            length,
            now,
            tracks: &tracks,
            paste: sheet::can_paste(&self.anim_ui.clipboard),
        };
        let choice = grid.show(ui, theme, &mut state);
        let mut update = choice.picked || (state.anchor, state.cursor) != prior;
        if choice.copy {
            let selected = state.selection(&tracks);
            match sheet::copy(&cx.world.arena, picture, &selected) {
                Ok(frames) => {
                    self.anim_ui.clipboard = frames;
                    cx.notify(tr!("sheet-copied", count = selected.span()));
                }
                Err(error) => cx.fail(error),
            }
        } else if let Some(command) = choice.command {
            let advance = matches!(command, Command::Name(_));
            let selection = state.selection(&tracks);
            let change = sheet::change(
                &cx.world.arena,
                picture,
                &selection,
                command,
                &self.anim_ui.clipboard,
            );
            match change {
                Ok((edit, selected)) => {
                    if edit.is_none_or(|edit| Self::apply(cx, edit)) {
                        if advance {
                            let row = selected.end.min(length.saturating_sub(1));
                            state.extend = false;
                            state.pick(
                                Cell {
                                    col: state.cursor.col,
                                    row,
                                },
                                false,
                            );
                            state.focus_entry = true;
                            state.reveal = true;
                        } else if selection != selected {
                            state.restore(&tracks, &selected);
                        }
                        update = true;
                    }
                }
                Err(error) => {
                    state.focus_entry = advance;
                    cx.fail(error);
                }
            }
        }
        if update {
            if let Some(&track) = tracks.get(state.cursor.col) {
                self.anim_ui.selection_picture = Some(picture);
                self.anim_ui.selection = Some(state.selection(&tracks));
                self.anim_ui.picked_keys.clear();
                self.pick_timing(&cx.world.arena, track, state.cursor.row, false);
            } else {
                self.go_to_frame(&cx.world.arena, i64::from(state.cursor.row));
            }
            ui.ctx().request_repaint();
        }
        if choice.close {
            Outcome::Cancel
        } else {
            ui.data_mut(|data| data.insert_temp(id, state));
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
