//! Exposure sheet editing and timing exchange.

mod controls;
mod cues;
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
        if let Err(error) = state.cues.refresh(sequence, cx.world.arena.revision()) {
            cx.fail(error);
            return Outcome::Cancel;
        }
        if state.cues.active() {
            state.cues.show(ui, theme, cx, picture, length);
            ui.data_mut(|data| data.insert_temp(id, state));
            return Outcome::Open;
        }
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

    /// CSV can represent only drawing columns. Include reserved headings
    /// in the count even when the column has no cue yet.
    pub(crate) fn csv_cue_count(
        arena: &sue_core::Arena,
        picture: EntityId,
    ) -> Result<usize, String> {
        let sequence = anim::timeline(arena, picture)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
        Ok(cues::count(&anim::xdts::Cues::of(sequence)?))
    }

    /// Writes timing in the selected format.
    pub(crate) fn export_exposure_sheet(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        pick: &sue_wm::FilePick,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        let arena = &cx.world.arena;
        let format = match anim::SheetFormat::of(path) {
            Ok(format) => format,
            Err(error) => return cx.fail(error),
        };
        // A mobile picker can change the suffix. The XDTS path never
        // passed through the CSV loss confirmation, so fail before writing.
        let skipped = if format == anim::SheetFormat::Csv {
            match Self::csv_cue_count(arena, picture) {
                Ok(count) => count,
                Err(error) => return cx.fail(error),
            }
        } else {
            0
        };
        if skipped > 0 && pick.type_of(path).is_none() {
            return cx.fail(tr!("sheet-csv-renamed"));
        }
        let (bytes, omitted) = match format.encode(arena, picture) {
            Ok(bytes) => bytes,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let length = anim::length(arena, picture);
        match write_atomic(path, &bytes) {
            Ok(()) if skipped > 0 => cx.saved(path, tr!("sheet-csv-omitted", count = skipped)),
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
        self.import_sheet_bytes(cx, picture, format, bytes);
    }

    fn import_sheet_bytes(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        format: anim::SheetFormat,
        bytes: Vec<u8>,
    ) {
        if format == anim::SheetFormat::Xdts {
            match anim::xdts::tables(&bytes) {
                Ok(tables) if tables.len() > 1 => {
                    self.ask_sheet_table(&cx.world.arena, picture, bytes, tables);
                    return;
                }
                Err(error) => return cx.fail(error),
                Ok(_) => {}
            }
        }
        let change = format.decode(&cx.world.arena, picture, &bytes);
        self.finish_sheet_import(cx, change);
    }

    pub(crate) fn finish_sheet_import(
        &mut self,
        cx: &mut AppletContext<'_>,
        change: Result<Option<crate::doc::Edit>, String>,
    ) {
        match change {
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
