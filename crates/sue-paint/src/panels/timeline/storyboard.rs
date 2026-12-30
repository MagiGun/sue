//! Storyboard drafts are private to the dialog. Opening one, playing it
//! or cancelling it never tags a timeline or writes a history step.

pub(crate) mod cut;
mod export;
mod sound;
#[cfg(test)]
mod tests;
mod timing;
mod view;

use crate::anim;
use crate::anim::storyboard::{Board, MAX_PANELS};
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

#[derive(Default)]
pub(crate) struct State {
    visited: Option<(EntityId, usize)>,
    pending: Option<export::Pending>,
    lists: cut::Lists,
    silent: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Finish {
    #[default]
    Keep,
    Jump,
    Sheet,
    Movie,
    FullMovie,
    ExportList,
    ImportList,
}

#[derive(Clone, Debug)]
pub(crate) struct Form {
    board: Board,
    range: [u32; 2],
    selected: usize,
    local: u32,
    playing: Option<(f64, u32)>,
    sound: bool,
    has_sound: bool,
    timing: bool,
    preview: sound::Preview,
    cache: view::Cache,
    finish: Finish,
    error: Option<String>,
}

fn append(board: &mut Board, arena: &Arena, [first, last]: [u32; 2]) -> Result<usize, String> {
    let title = anim::setup::labels(arena, board.picture())
        .into_iter()
        .find(|label| label.frame == first)
        .map_or_else(String::new, |label| label.name);
    board.add(board.active(), first, last, title)
}

impl Form {
    fn select(&mut self, index: usize) {
        self.playing = None;
        self.local = 0;
        self.selected = index.min(self.board.panels.len().saturating_sub(1));
        self.error = None;
    }

    fn duplicate(&mut self) {
        if self.board.panels.len() >= MAX_PANELS {
            self.error = Some(tr!("board-full"));
            return;
        }
        let Some(mut panel) = self
            .board
            .panels
            .get(self.selected)
            .map(anim::storyboard::Panel::copied)
        else {
            return;
        };
        // Duplicate the shot without duplicating the preceding edit.
        panel.overlap = 0;
        panel.transition = Default::default();
        self.board.panels.insert(self.selected + 1, panel);
        self.select(self.selected + 1);
    }

    fn move_by(&mut self, delta: isize) {
        let i = self.selected;
        let j = i.saturating_add_signed(delta);
        if i == j || j >= self.board.panels.len() {
            return;
        }
        // A transition belongs to the cut. Sound offsets travel with the
        // shot. If a new neighbor is too short, restore the entire draft.
        self.swap_shots(i, j);
        let end = (i.max(j) + 2).min(self.board.panels.len());
        for index in i.min(j)..end {
            if self.board.panels[index].overlap > self.board.max_overlap(index) {
                self.swap_shots(i, j);
                self.playing = None;
                self.error = Some(tr!("board-move-overlap"));
                return;
            }
        }
        self.select(j);
    }

    fn swap_shots(&mut self, i: usize, j: usize) {
        let panels = &mut self.board.panels;
        let first = (panels[i].transition, panels[i].overlap);
        let second = (panels[j].transition, panels[j].overlap);
        panels.swap(i, j);
        (panels[i].transition, panels[i].overlap) = first;
        (panels[j].transition, panels[j].overlap) = second;
    }

    fn remove_selected(&mut self) {
        let i = self.selected;
        let panels = &mut self.board.panels;
        if i > 0
            && let Some(next) = panels.get(i + 1)
            && panels[i - 1].duration <= panels[i - 1].overlap + next.overlap
        {
            self.playing = None;
            self.error = Some(tr!("board-move-overlap"));
            return;
        }
        panels.remove(i);
        if i == 0
            && let Some(first) = panels.first_mut()
        {
            first.overlap = 0;
            first.transition = Default::default();
        }
        self.select(i);
    }

    fn time(&self) -> u32 {
        self.board.start(self.selected).saturating_add(self.local)
    }

    fn seek(&mut self, time: u32) {
        if let Some((panel, local)) = self.board.at(time) {
            self.selected = panel;
            self.local = local;
        }
    }

    fn toggle(&mut self, now: f64) {
        if self.playing.take().is_some() || self.board.panels.is_empty() {
            return;
        }
        if let Err(error) = self.board.validate() {
            self.error = Some(error);
            return;
        }
        if self.time() + 1 >= self.board.frames() {
            self.seek(0)
        }
        self.error = None;
        self.playing = Some((now, self.time()));
    }

    fn tick(&mut self, now: f64) {
        let Some((start, first)) = self.playing else {
            return;
        };
        let elapsed = ((now - start).max(0.0) * self.board.rate().as_f64()).floor() as u32;
        let frame = first.saturating_add(elapsed);
        let frames = self.board.frames();
        if frame >= frames {
            self.playing = None;
            self.seek(frames.saturating_sub(1));
        } else {
            self.seek(frame)
        }
    }
}

impl SuePaint {
    pub(crate) fn storyboard_command(&mut self, cx: &mut AppletContext<'_>, command: &str) {
        if let Err(error) = self.board_action(cx, command) {
            cx.fail(error)
        }
    }

    fn board_action(&mut self, cx: &mut AppletContext<'_>, command: &str) -> Result<(), String> {
        let picture = self.picture().ok_or_else(|| tr!("board-changed"))?;
        let arena = &cx.world.arena;
        let mut board = Board::open(arena, picture)?;
        let sequence = anim::timeline(arena, picture).ok_or_else(|| tr!("board-changed"))?;
        let frame = self
            .doc()
            .map_or(0, |doc| doc.frame)
            .min(anim::length(arena, picture) - 1);
        let picked = self.timeline_selection(arena, sequence);
        let range = if picked.span() > 1 && picked.end <= anim::length(arena, picture) {
            [picked.start, picked.end - 1]
        } else {
            [frame, frame]
        };
        let remembered = self
            .anim_ui
            .board
            .visited
            .filter(|(id, i)| *id == picture && *i < board.panels.len())
            .map(|(_, i)| i);
        let current = board.current(frame, remembered);
        match command {
            "anim.storyboard.add" => {
                let i = append(&mut board, arena, range)?;
                if let Some(edit) = board.edit(arena, None)?
                    && Self::apply(cx, edit)
                {
                    self.anim_ui.board.visited = Some((picture, i));
                    cx.notify(tr!("board-added", number = i + 1));
                }
            }
            "anim.storyboard.prev" | "anim.storyboard.next" => {
                let count = board.panels.len();
                if count == 0 {
                    return Err(tr!("board-empty"));
                }
                let next = if command == "anim.storyboard.next" {
                    current.map_or(0, |i| (i + 1) % count)
                } else {
                    current.map_or(count - 1, |i| (i + count - 1) % count)
                };
                if let Some(edit) = board.edit(arena, Some(next))?
                    && !Self::apply(cx, edit)
                {
                    return Ok(());
                }
                self.jump_to_panel(&cx.world.arena, &board, next);
            }
            "anim.storyboard.export" => return self.ask_cut_export(cx),
            "anim.storyboard.import" => self.ask_cut_import(cx),
            _ => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None
                }
                let has_sound = board.has_audio_tracks(&cx.world.arena);
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Board(Box::new(Form {
                    board,
                    range,
                    selected: current.or(remembered).unwrap_or(0),
                    local: 0,
                    playing: None,
                    sound: !self.anim_ui.board.silent,
                    has_sound,
                    timing: false,
                    preview: Default::default(),
                    cache: Default::default(),
                    finish: Finish::Keep,
                    error: None,
                })))));
            }
        }
        Ok(())
    }

    fn jump_to_panel(&mut self, arena: &Arena, board: &Board, index: usize) {
        self.anim_ui.selection = None;
        self.anim_ui.press = None;
        self.anim_ui.board.visited = Some((board.picture(), index));
        if let Some(doc) = self.doc_mut() {
            doc.playing = None
        }
        self.go_to_frame(arena, i64::from(board.panels[index].first));
    }

    pub(crate) fn storyboard_ok(&mut self, cx: &mut AppletContext<'_>, mut form: Box<Form>) {
        if self.picture() != Some(form.board.picture()) {
            cx.fail(tr!("board-changed"));
            return;
        }
        let jump = (form.finish == Finish::Jump).then_some(form.selected);
        let edit = match form.board.edit(&cx.world.arena, jump) {
            Ok(edit) => edit,
            Err(reason) => {
                form.finish = Finish::Keep;
                form.playing = None;
                form.error = Some(reason);
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Board(form))));
                return;
            }
        };
        if let Some(edit) = edit
            && !Self::apply(cx, edit)
        {
            form.finish = Finish::Keep;
            form.playing = None;
            form.error = Some(tr!("board-apply-failed"));
            self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Board(form))));
            return;
        }
        self.anim_ui.board.visited =
            (!form.board.panels.is_empty()).then_some((form.board.picture(), form.selected));
        self.anim_ui.board.silent = !form.sound;
        match form.finish {
            Finish::Keep => {}
            Finish::Jump => self.jump_to_panel(&cx.world.arena, &form.board, form.selected),
            Finish::Sheet | Finish::Movie | Finish::FullMovie => self.pick_board_export(
                cx,
                form.board.picture(),
                form.finish != Finish::Sheet,
                form.finish == Finish::FullMovie,
            ),
            Finish::ExportList => {
                if let Err(error) = self.ask_cut_export(cx) {
                    cx.fail(error);
                }
            }
            Finish::ImportList => self.ask_cut_import(cx),
        }
    }
}
