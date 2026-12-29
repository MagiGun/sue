//! Vertical XDTS cue columns. Their frame numbers match the drawing grid,
//! but they have no relationship to a folder, cel or camera key.

mod editor;
mod reading;
#[cfg(test)]
mod reading_tests;
#[cfg(test)]
mod tests;

use crate::anim::xdts::{self, CueKind, Cues, HOLD};
use crate::studio::SuePaint;
use egui::Ui;
use std::sync::Arc;
use sue_core::EntityId;
use sue_model::Sequence;
use sue_wm::{AppletContext, Theme};

use CueKind::{Camera, Dialogue};

pub(super) fn count(data: &Cues) -> usize {
    data.names(Dialogue).len() + data.names(Camera).len()
}

fn column(data: &Cues, index: usize) -> (CueKind, usize) {
    let dialogue = data.names(Dialogue).len();
    if index < dialogue {
        (Dialogue, index)
    } else {
        (Camera, index - dialogue)
    }
}

fn title(data: &Cues, index: usize) -> String {
    let (kind, track) = column(data, index);
    let label = match kind {
        Dialogue => tr!("sheet-cue-dialogue"),
        Camera => tr!("sheet-cue-camera"),
    };
    tr!(
        "sheet-cue-title",
        kind = label,
        index = track + 1,
        name = &data.names(kind)[track]
    )
}

#[derive(Clone, Default)]
pub(super) struct Panel {
    revision: Option<u64>,
    data: Arc<Cues>,
    titles: Arc<[String]>,
    /// Sparse frame starts. A hold can have its own camera parameters
    /// but never becomes a navigation stop.
    starts: Arc<[Vec<u32>]>,
    /// Browsing a note must not replace the drawing selection or cel entry.
    focus: Option<(usize, u32)>,
    drawing: Option<u32>,
    suggestion: Option<(usize, u32)>,
    editor: Option<Editor>,
    pub(super) jump: Option<(usize, u32)>,
}

impl Panel {
    pub(super) fn refresh(&mut self, sequence: &Sequence, revision: u64) -> Result<(), String> {
        if self.revision != Some(revision) {
            let next = Cues::of(sequence)?;
            if self.editor.is_some() && *self.data != next {
                return Err(tr!("sheet-cue-changed"));
            }
            self.titles = (0..count(&next)).map(|i| title(&next, i)).collect();
            self.starts = (0..count(&next))
                .map(|i| {
                    let (kind, track) = column(&next, i);
                    next.cells(kind, track)
                        .filter(|(_, values)| values.first().is_some_and(|s| s != HOLD))
                        .map(|(frame, _)| frame)
                        .collect()
                })
                .collect();
            self.focus = self.jump.or(self.focus).filter(|(i, _)| *i < count(&next));
            self.data = Arc::new(next);
            self.suggestion = self.drawing.and_then(|frame| self.suggest(frame));
            self.revision = Some(revision);
        }
        Ok(())
    }

    pub(super) fn count(&self) -> usize {
        self.titles.len()
    }

    pub(super) fn title(&self, index: usize) -> &str {
        &self.titles[index]
    }

    pub(super) fn caption(&self, index: usize) -> String {
        let (kind, track) = column(&self.data, index);
        let name = &self.data.names(kind)[track];
        match kind {
            Dialogue => tr!("sheet-cue-dialogue-short", index = track + 1, name = name),
            Camera => tr!("sheet-cue-camera-short", index = track + 1, name = name),
        }
    }

    pub(super) fn preview(&self, index: usize, frame: u32) -> Option<String> {
        let (kind, track) = column(&self.data, index);
        let values = self.data.cell(kind, track, frame)?;
        let mut parts = values.iter().map(String::as_str);
        let first = parts.next()?;
        let mut label = if first == HOLD {
            tr!("sheet-cue-hold")
        } else {
            first.to_owned()
        };
        for part in parts.filter(|part| !part.is_empty()) {
            if !label.is_empty() {
                label.push_str(" / ");
            }
            label.push_str(part);
        }
        Some(if label.trim().is_empty() {
            tr!("sheet-cue-empty")
        } else {
            label
        })
    }

    pub(super) fn open(&mut self, index: usize, frame: u32, heading: bool) {
        if index < self.count() && !heading {
            self.focus = Some((index, frame));
        }
        self.editor = Some(if self.count() == 0 {
            Editor::add(Dialogue, frame)
        } else {
            let (kind, track) = column(&self.data, index);
            if heading {
                Editor {
                    kind,
                    track,
                    frame,
                    draft: Draft::Rename(self.data.names(kind)[track].clone()),
                }
            } else {
                Editor::cell(&self.data, index, frame)
            }
        });
    }

    pub(super) fn active(&self) -> bool {
        self.editor.is_some()
    }

    /// The editor temporarily replaces the grid, including its shortcuts.
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        length: u32,
    ) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let action = editor.show(ui, theme, self, length);
        if matches!(editor.draft, Draft::Cell { .. }) {
            let cell = (editor.index(&self.data), editor.frame);
            if self.focus != Some(cell) {
                self.focus = Some(cell);
                self.jump = Some(cell);
            }
        }
        let keep = match action {
            Action::Stay => true,
            Action::Cancel => false,
            Action::Arrange(op) => {
                let column = editor.index(&self.data);
                match xdts::arrange_column(&cx.world.arena, picture, editor.kind, editor.track, op)
                {
                    Err(error) => {
                        cx.fail(error);
                        true
                    }
                    Ok(edit) => {
                        let applied = edit.is_none_or(|edit| SuePaint::apply(cx, edit));
                        if applied {
                            let next = match op {
                                xdts::ColumnEdit::MoveTo(to) => Some(column - editor.track + to),
                                xdts::ColumnEdit::RemoveEmpty => {
                                    self.count().checked_sub(2).map(|last| last.min(column))
                                }
                            };
                            self.jump = next.map(|slot| (slot, editor.frame));
                        }
                        !applied
                    }
                }
            }
            Action::Apply | Action::Clear => {
                self.jump = editor.commit(cx, picture, &self.data, action == Action::Clear);
                self.jump.is_none()
            }
        };
        if keep {
            self.editor = Some(editor);
        } else {
            ui.ctx().request_repaint();
        }
    }
}

#[derive(Clone)]
struct Editor {
    kind: CueKind,
    track: usize,
    frame: u32,
    draft: Draft,
}

#[derive(Clone)]
enum Draft {
    Add(String),
    Rename(String),
    Cell { values: Vec<String>, hold: bool },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Stay,
    Cancel,
    Arrange(xdts::ColumnEdit),
    Apply,
    Clear,
}

impl Editor {
    fn add(kind: CueKind, frame: u32) -> Self {
        Self {
            kind,
            track: 0,
            frame,
            draft: Draft::Add(String::new()),
        }
    }

    fn cell(data: &Cues, index: usize, frame: u32) -> Self {
        let (kind, track) = column(data, index);
        let mut values = data.cell(kind, track, frame).unwrap_or_default().to_vec();
        let hold = values.first().is_some_and(|s| s == HOLD);
        if hold {
            values[0].clear();
        }
        Self {
            kind,
            track,
            frame,
            draft: Draft::Cell { values, hold },
        }
    }

    fn index(&self, data: &Cues) -> usize {
        let offset = if self.kind == Dialogue {
            0
        } else {
            data.names(Dialogue).len()
        };
        offset + self.track
    }

    // One edit per submission. Never clear a row just because an input
    // happened to contain an empty or whitespace-only string.
    fn commit(
        &self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        data: &Cues,
        clear: bool,
    ) -> Option<(usize, u32)> {
        let arena = &cx.world.arena;
        let mut index = self.index(data);
        let change = match &self.draft {
            Draft::Add(name) => {
                let track = data.names(self.kind).len();
                index += track;
                xdts::set_heading(arena, picture, self.kind, track, name)
            }
            Draft::Rename(name) => xdts::set_heading(arena, picture, self.kind, self.track, name),
            Draft::Cell { values, hold } => {
                let values = if clear {
                    Vec::new()
                } else {
                    instruction(self.kind, values, *hold)
                };
                xdts::set_cue(arena, picture, self.kind, self.track, self.frame, &values)
            }
        };
        match change {
            Ok(edit) => edit
                .is_none_or(|edit| SuePaint::apply(cx, edit))
                .then_some((index, self.frame)),
            Err(error) => {
                cx.fail(error);
                None
            }
        }
    }
}

fn instruction(kind: CueKind, values: &[String], hold: bool) -> Vec<String> {
    if !hold {
        return values.to_vec();
    }
    let mut row = vec![HOLD.to_owned()];
    if kind == Camera && values.len() > 1 {
        row.extend_from_slice(&values[1..]);
    }
    row
}
