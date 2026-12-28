//! Mark an ink drawing and verify the proposed colors before changing
//! anything. Preview, edits and keyboard actions all operate on a draft.

mod clear;
mod controls;
mod preview;
mod proof;
mod sweep;
#[cfg(test)]
mod tests;
use super::{Dialog, Footer, Outcome, note};
use crate::studio::SuePaint;
use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_picture::anim::{
    self,
    color_pins::{self as pins, Mark, Pins, track::Problem},
};
use sue_wm::{AppletContext, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Add,
    Sweep,
    Exclude,
    Move,
    Pan,
}

#[derive(Clone)]
pub(crate) struct Review {
    page: EntityId,
    folder: EntityId,
    first: u32,
    last: u32,
    length: u32,
    initial_limit: Option<u32>,
    rejected_limit: Option<u32>,
    reverse: bool,
    run: pins::Review,
    selected: Option<u32>,
    current: usize,
    color: [u8; 4],
    swatch: Option<EntityId>,
    tool: Tool,
    original: bool,
    proof: Option<proof::Proof>,
    opening: u32,
    marks_only: bool,
    clearing: Option<clear::Clear>,
    clear_notice: Option<String>,
    error: Option<String>,
    history: Vec<Pins>,
    view: preview::View,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ColorPins")
            .field("folder", &self.folder)
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(
        arena: &Arena,
        page: EntityId,
        folder: EntityId,
        frame: u32,
        rgb: [u8; 3],
    ) -> Result<Self, String> {
        let length = anim::length(arena, page);
        let last = length.saturating_sub(1);
        let instructions = || Pins::read(arena, folder).ok_or_else(|| tr!("color-pins-invalid"));
        // The current exposure can be a later use of an earlier cel.
        // Select by ink identity and allow the first pin to travel in
        // either direction without adjusting the range first.
        let (first, last, initial_limit, run) =
            match pins::Review::try_new(arena, page, folder, 0..=last, false, instructions()?) {
                Ok(run) => (0, last, None, run),
                Err(pins::ReviewError::Drawings(limit)) => {
                    // A full cut did not fit. Start with at most 24 exposure
                    // frames, leaving room for large 1080p masks on the web.
                    // Select the actual occurrence even when it is a reuse.
                    let seq =
                        anim::timeline(arena, page).ok_or_else(|| tr!("color-pins-folder"))?;
                    let index =
                        anim::track_of(seq, folder).ok_or_else(|| tr!("color-pins-folder"))?;
                    let track = &seq.tracks[index];
                    let focus = anim::cel_at(track, seq.rate, frame)
                        .and_then(|cel| pins::ink_for_cel(arena, cel))
                        .map(|_| frame)
                        .or_else(|| {
                            anim::visible_keys(track, seq.rate, 0..length)
                                .filter_map(|(f, cel, _)| pins::ink_for_cel(arena, cel?).map(|_| f))
                                .min_by_key(|f| f.abs_diff(frame))
                        })
                        .unwrap_or(limit);
                    let first = focus.saturating_sub(12).min(length.saturating_sub(24));
                    let last = (first + 23).min(last);
                    let run = pins::Review::new(
                        arena,
                        page,
                        folder,
                        first..=last,
                        false,
                        instructions()?,
                    )?;
                    (first, last, Some(limit), run)
                }
                Err(reason) => return Err(reason.message()),
            };
        let current = anim::timeline(arena, page)
            .and_then(|seq| {
                let track = anim::track_of(seq, folder)?;
                let cel = anim::cel_at(&seq.tracks[track], seq.rate, frame)?;
                pins::ink_for_cel(arena, cel)
            })
            .and_then(|ink| run.drawings().iter().position(|d| d.ink == ink))
            .or_else(|| run.drawings().iter().position(|d| d.frame >= frame))
            .unwrap_or(0);
        let [r, g, b] = rgb;
        Ok(Self {
            page,
            folder,
            first,
            last,
            length,
            initial_limit,
            rejected_limit: None,
            reverse: false,
            run,
            selected: None,
            current,
            color: [r, g, b, 255],
            swatch: None,
            tool: Tool::Add,
            original: false,
            proof: None,
            opening: frame,
            marks_only: false,
            clearing: None,
            clear_notice: None,
            error: None,
            history: Vec::new(),
            view: preview::View::default(),
        })
    }

    pub(super) fn footer(&self) -> Footer {
        if self.clearing.is_some() {
            return Footer {
                accept: Some(tr!("color-pins-clear-generated")),
                cancel: Some(tr!("cancel")),
                danger: true,
                ..Footer::default()
            };
        }
        Footer {
            accept: Some(if self.saving_only() {
                tr!("color-pins-keep")
            } else {
                tr!("color-pins-apply")
            }),
            cancel: Some(tr!("cancel")),
            ..Footer::default()
        }
    }

    pub(super) fn can_apply(&self) -> bool {
        !self.view.sweep.active()
            && self.error.is_none()
            && if self.clearing.is_some() {
                true
            } else if self.saving_only() {
                self.run.can_save_marks()
            } else {
                self.rejected_limit.is_none() && self.run.ready() && self.run.regions() > 0
            }
    }

    fn rescan(&mut self, arena: &Arena, first: u32, last: u32, reverse: bool) {
        if !self.run.current(arena) {
            self.error = Some(tr!("color-pins-changed"));
            return;
        }
        let ink = self.run.drawings()[self.current].ink;
        match pins::Review::try_new(
            arena,
            self.page,
            self.folder,
            first..=last,
            reverse,
            self.run.pins().clone(),
        ) {
            Ok(run) => {
                self.current = run
                    .drawings()
                    .iter()
                    .position(|d| d.ink == ink)
                    .unwrap_or(0);
                self.first = first;
                self.last = last;
                self.initial_limit = None;
                self.rejected_limit = None;
                self.reverse = reverse;
                self.run = run;
                self.error = None;
                self.view.reset();
            }
            // The previous run remains editable. Never silently paint its
            // smaller range after the artist asked for a larger pass.
            Err(pins::ReviewError::Drawings(frame)) => {
                self.initial_limit = None;
                self.rejected_limit = Some(frame);
            }
            Err(reason) => self.error = Some(reason.message()),
        }
    }

    fn select(&mut self, arena: &Arena, id: Option<u32>) {
        self.clear_notice = None;
        self.selected = id;
        if let Some(p) = id.and_then(|id| self.run.pins().get(id)) {
            self.color = p.rgba(arena);
            self.swatch = p.swatch;
        }
    }

    fn change(&mut self, updated: Pins) {
        if updated == *self.run.pins() {
            return;
        }
        self.clear_notice = None;
        let old = self.run.pins().clone();
        if let Err(e) = self.run.restart(updated) {
            self.error = Some(e);
            return;
        }
        self.error = None;
        if self.history.len() == 24 {
            self.history.remove(0);
        }
        self.history.push(old);
        self.view.invalidate();
    }

    fn place(&mut self, id: Option<u32>, at: [f32; 2]) {
        let ink = self.run.drawings()[self.current].ink;
        let mut updated = self.run.pins().clone();
        let mark = Mark { ink, at };
        if let Some(id) = id {
            if let Some(pin) = updated.pins.iter_mut().find(|p| p.id == id) {
                pin.place(mark);
            }
            self.tool = Tool::Add;
        } else if let Some(id) =
            updated.add(mark, self.color, self.swatch, self.tool == Tool::Exclude)
        {
            self.selected = Some(id);
        } else {
            self.error = Some(tr!("color-pins-full"));
            return;
        }
        self.change(updated);
    }

    fn undo_pin_edit(&mut self, arena: &Arena) {
        if let Some(old) = self.history.pop() {
            self.error = self.run.restart(old).err();
            self.select(arena, None);
            if self.tool != Tool::Sweep {
                self.tool = Tool::Add;
            }
            self.view.invalidate();
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if !self.run.current(arena) {
            self.error = Some(tr!("color-pins-changed"));
            note(ui, &tr!("color-pins-changed"), theme);
            return Outcome::Open;
        }
        if self.clearing.is_some() {
            return self.confirm_clear(ui, theme);
        }
        // Never loop over the whole sequence in an input event. A new
        // point invalidates this pass and the next repaint resumes it.
        if !self.marks_only
            && self.rejected_limit.is_none()
            && !self.run.ready()
            && self.run.failure().is_none()
            && self.error.is_none()
        {
            if self.run.step(arena).is_err() {
                self.view.invalidate();
            }
            ui.ctx().request_repaint();
        }
        let narrow = ui.available_width() < 580.;
        if self.proof.is_some() {
            self.proof(ui, theme, arena);
            return Outcome::Open;
        }
        self.navigation(ui, theme, arena);
        self.color_tools(ui, theme, arena);
        if self.proof.is_some() {
            ui.ctx().request_repaint();
            return Outcome::Open;
        }
        let screen = ui.ctx().content_rect();
        let room = ui.available_height();
        let reserve = if narrow { 238. } else { 142. };
        let height = (room - reserve)
            .min(screen.height() * 0.57)
            .clamp(136., 430.);
        self.preview(ui, theme, arena, height);
        self.selection_tools(ui, theme, arena);
        if self.clearing.is_some() {
            return Outcome::Invalid;
        }
        if let Some(message) = &self.clear_notice {
            note(ui, message, theme);
        }
        self.settings(ui, theme, arena);
        if let Some(limit) = self.initial_limit {
            note(
                ui,
                &tr!(
                    "color-pins-short-window",
                    frame = limit + 1,
                    first = self.first + 1,
                    last = self.last + 1,
                    count = pins::MAX_DRAWINGS
                ),
                theme,
            );
        }
        if let Some(error) = &self.error {
            note(ui, error, theme);
        } else if self.marks_only && self.run.can_save_marks() {
            note(ui, &tr!("color-pins-only-ready"), theme);
        } else if let Some(frame) = self.rejected_limit {
            note(ui, &pins::ReviewError::Drawings(frame).message(), theme);
        } else if let Some(reason) = self.run.failure() {
            note(ui, &reason.message(), theme);
        } else if !self.run.ready() {
            note(
                ui,
                &tr!(
                    "color-pins-progress",
                    done = self.run.processed(),
                    total = self.run.drawings().len()
                ),
                theme,
            );
            ui.ctx().request_repaint();
        } else if self.run.pins().pins.is_empty() {
            if self.tool != Tool::Sweep {
                note(ui, &tr!("color-pins-start"), theme);
            }
        } else {
            let issues = self.run.drawings().iter().filter(|d| d.uncertain()).count();
            note(
                ui,
                &tr!(
                    "color-pins-summary",
                    count = self.run.regions(),
                    drawings = self.run.drawings().len(),
                    review = issues,
                    skipped = self.run.skipped()
                ),
                theme,
            );
            if self.run.drawings().iter().any(|d| d.repeated) {
                note(ui, &tr!("color-pins-hold"), theme);
            }
        }
        Outcome::Open
    }
}

impl SuePaint {
    pub(crate) fn open_color_pins(&mut self, cx: &mut AppletContext<'_>) {
        let Some(doc) = self.doc() else {
            return;
        };
        let arena = &cx.world.arena;
        let Some(folder) = anim::timeline(arena, doc.picture)
            .and_then(|seq| self.cel_target(arena, seq, doc.track))
        else {
            cx.fail(tr!("color-pins-folder"));
            return;
        };
        let rgb = if self.sub_active { self.sub } else { self.main };
        match Review::new(arena, doc.picture, folder, doc.frame, rgb) {
            Ok(review) => self.dialog = Some(Dialog::ColorPins(Box::new(review))),
            Err(msg) => cx.fail(msg),
        }
    }

    pub(super) fn color_pins_ok(
        &mut self,
        cx: &mut AppletContext<'_>,
        review: &mut Review,
    ) -> bool {
        if !review.can_apply() {
            return false;
        }
        if self.picture() != Some(review.page) {
            review.error = Some(tr!("color-pins-changed"));
            return false;
        }
        let result = if review.clearing.is_some() {
            review.clear_edit(&cx.world.arena)
        } else {
            review.run.edit(&cx.world.arena, review.saving_only())
        };
        match result {
            Ok(edit) => Self::apply(cx, edit),
            Err(error) => {
                review.clearing = None;
                review.error = Some(error);
                false
            }
        }
    }
}
