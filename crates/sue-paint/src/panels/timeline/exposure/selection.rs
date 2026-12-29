//! Selection coordinates are columns of the displayed sheet. A camera,
//! sound or layer track between two folders is never part of the range.

use crate::anim::editing::Selection;
use egui::{Key, Pos2, Rect, Ui, Vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Cell {
    pub col: usize,
    pub row: u32,
}

#[derive(Clone, Default)]
pub(super) struct State {
    pub anchor: Cell,
    pub cursor: Cell,
    pub extend: bool,
    pub dragging: bool,
    pub reveal: bool,
    pub entry: String,
    pub focus_entry: bool,
    pub seen: u64,
    pub cues: super::cues::Panel,
}

impl State {
    pub fn open(
        tracks: &[usize],
        current: usize,
        now: u32,
        length: u32,
        selection: Option<&Selection>,
    ) -> Self {
        let cursor = Cell {
            col: tracks.iter().position(|&i| i == current).unwrap_or(0),
            row: now.min(length.saturating_sub(1)),
        };
        let mut state = Self {
            anchor: cursor,
            cursor,
            reveal: true,
            ..Self::default()
        };
        if let Some(pick) = selection.filter(|s| s.end <= length) {
            state.restore(tracks, pick);
        }
        state
    }

    pub fn restore(&mut self, tracks: &[usize], pick: &Selection) {
        if !pick.tracks.is_empty()
            && pick.span() > 0
            && let Some(col) = tracks
                .windows(pick.tracks.len())
                .position(|slice| slice == pick.tracks)
        {
            self.anchor = Cell {
                col: col + pick.tracks.len() - 1,
                row: pick.end - 1,
            };
            self.cursor = Cell {
                col,
                row: pick.start,
            };
            self.reveal = true;
        }
    }

    pub fn pick(&mut self, cell: Cell, shift: bool) {
        if !shift && !self.extend {
            self.anchor = cell;
        }
        self.extend = false;
        self.cursor = cell;
        self.entry.clear();
    }

    pub fn columns(&self) -> std::ops::RangeInclusive<usize> {
        self.anchor.col.min(self.cursor.col)..=self.anchor.col.max(self.cursor.col)
    }

    pub fn rows(&self) -> std::ops::RangeInclusive<u32> {
        self.anchor.row.min(self.cursor.row)..=self.anchor.row.max(self.cursor.row)
    }

    pub fn selection(&self, tracks: &[usize]) -> Selection {
        let columns = tracks.get(self.columns()).unwrap_or_default().to_vec();
        Selection::dragged(columns, self.anchor.row, self.cursor.row)
    }

    pub fn move_by(&mut self, key: Key, shift: bool, count: usize, length: u32) {
        let mut to = self.cursor;
        let last = length.saturating_sub(1);
        match key {
            Key::ArrowUp => to.row = to.row.saturating_sub(1),
            Key::ArrowDown => to.row = (to.row + 1).min(last),
            Key::ArrowLeft => to.col = to.col.saturating_sub(1),
            Key::ArrowRight => to.col = (to.col + 1).min(count.saturating_sub(1)),
            Key::Home => to.row = 0,
            Key::End => to.row = last,
            _ => return,
        }
        self.pick(to, shift);
        self.reveal = true;
    }
}

/// The press can scroll out of view. Keep following its pointer even
/// after the original cell no longer has a widget.
pub(super) struct Body {
    pub viewport: Rect,
    pub origin: Pos2,
    pub step: Vec2,
    pub count: usize,
    pub length: u32,
}

impl Body {
    fn at(&self, pointer: Pos2) -> Cell {
        let pos = self.viewport.shrink(0.5).clamp(pointer) - self.origin;
        Cell {
            col: ((pos.x / self.step.x).floor() as usize).min(self.count.saturating_sub(1)),
            row: ((pos.y / self.step.y).floor() as u32).min(self.length.saturating_sub(1)),
        }
    }

    pub fn drag(&self, ui: &Ui, state: &mut State) {
        if !state.dragging {
            return;
        }
        if let Some(pointer) = ui.ctx().pointer_latest_pos() {
            state.cursor = self.at(pointer);
            let delta = (self.viewport.clamp(pointer) - pointer).clamp(-self.step, self.step);
            if delta != Vec2::ZERO {
                ui.scroll_with_delta_animation(delta, egui::style::ScrollAnimation::none());
            }
        }
        state.dragging = ui.input(|i| i.pointer.primary_down());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn reversed_rectangle_keeps_its_anchor_and_skips_unshown_tracks() {
        let tracks = [2, 5, 9];
        let mut state = State::open(&tracks, 9, 12, 20, None);
        state.pick(Cell { col: 0, row: 4 }, true);
        assert_eq!(
            state.selection(&tracks),
            Selection::dragged(vec![2, 5, 9], 4, 12)
        );
        state.move_by(Key::ArrowRight, true, tracks.len(), 20);
        state.move_by(Key::Home, true, tracks.len(), 20);
        assert_eq!(
            state.selection(&tracks),
            Selection::dragged(vec![5, 9], 0, 12)
        );
        state.move_by(Key::End, false, tracks.len(), 20);
        assert_eq!(
            state.selection(&tracks),
            Selection::dragged(vec![5], 19, 19)
        );
        state.extend = true;
        state.pick(Cell { col: 2, row: 1 }, false);
        assert_eq!(
            state.selection(&tracks),
            Selection::dragged(vec![5, 9], 1, 19)
        );
        assert!(!state.extend);
    }

    #[test]
    fn horizontal_selection_never_silently_gains_an_intervening_folder() {
        let cols = [1, 3, 4];
        let valid = Selection::dragged(vec![3, 4], 5, 11);
        let pick = State::open(&cols, 1, 0, 20, Some(&valid));
        assert_eq!(pick.selection(&cols), valid);
        for bad in [
            Selection::dragged(vec![1, 4], 5, 11),
            Selection::dragged(vec![3], 0, 20),
        ] {
            let pick = State::open(&cols, 1, 0, 20, Some(&bad));
            assert_eq!(pick.selection(&cols), Selection::dragged(vec![1], 0, 0));
        }
    }

    #[test]
    fn scrolled_drag_is_relative_to_the_sheet_and_stops_at_the_last_frame() {
        let body = Body {
            viewport: Rect::from_min_max(pos2(70., 32.), pos2(360., 302.)),
            origin: pos2(-170., -2666.),
            step: vec2(100., 30.),
            count: 5,
            length: 97,
        };
        assert_eq!(body.at(pos2(182., 67.)), Cell { col: 3, row: 91 });
        assert_eq!(body.at(pos2(490., 500.)), Cell { col: 4, row: 96 });
    }
}
