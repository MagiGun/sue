//! A temporary set of raster guides. Only Generate changes the arena.
//! Local undo stores guide and timing controls, never artwork.

mod controls;
mod proof;
#[cfg(test)]
mod tests;

use super::{
    Arena, EntityId, Outcome, Schedule, Theme, Ui,
    controls::{number, segment},
    guides::Map,
};
use crate::dialogs::note;
use egui::{Key, Modifiers};
use std::collections::VecDeque;
use sue_picture::anim::between::{
    MAX_OFFSET, Timing,
    raster::{self, Guide, MAX_GUIDES, MAX_REGIONS, MAX_VERTICES, Plan, Region},
};

type Point = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Preview,
    Match,
    Bend,
    Masks,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Pairing {
    First,
    Last(Point),
}

#[derive(Clone, Copy, Debug)]
struct Selection {
    tool: Tool,
    region: usize,
    guide: usize,
    last: bool,
}

#[derive(Clone, Debug)]
struct Before {
    timing: (u32, Timing),
    regions: Vec<Region>,
    selection: Selection,
}

#[derive(Clone, Debug)]
pub(crate) struct Review {
    pub(super) picture: EntityId,
    pub(super) folder: EntityId,
    pub(super) revision: u64,
    pub(super) plan: Plan,
    pub(super) schedule: Schedule,
    selected: Selection,
    pairing: Option<Pairing>,
    history: VecDeque<Before>,
    redo: Vec<Before>,
    dragging: Option<Before>,
    editing: bool,
    proof: proof::Canvas,
    checked: Option<Result<(), String>>,
    reviewed: Option<(u32, Timing)>,
    error: Option<String>,
    dark: bool,
    adjusting: bool,
}

impl Review {
    pub(super) fn new(
        arena: &Arena,
        picture: EntityId,
        folder: EntityId,
        frame: u32,
        fps: f64,
    ) -> Result<Self, String> {
        let plan = raster::plan(arena, picture, folder, frame)?;
        let limit = plan.frame_limit(arena);
        if limit == 0 {
            return Err(tr!("raster-guide-budget"));
        }
        let schedule = Schedule::new(plan.start, plan.end, limit, fps);
        Ok(Self {
            picture,
            folder,
            revision: arena.revision(),
            plan,
            schedule,
            selected: Selection {
                tool: Tool::Preview,
                region: 0,
                guide: 0,
                last: false,
            },
            pairing: None,
            history: VecDeque::new(),
            redo: Vec::new(),
            dragging: None,
            editing: false,
            proof: Default::default(),
            checked: None,
            reviewed: None,
            error: None,
            dark: false,
            adjusting: false,
        })
    }

    pub(super) fn prepared(&self) -> &raster::Preview {
        &self.proof.binding
    }

    pub(super) fn can_apply(&self) -> bool {
        self.error.is_none()
            && matches!(self.checked, Some(Ok(())))
            && self.pairing.is_none()
            && self.selected.tool == Tool::Preview
            && self.schedule.valid()
            && self.reviewed == Some((self.schedule.stride, self.schedule.timing))
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if self.revision != arena.revision() {
            self.error = Some(tr!("between-stale"));
            self.problem(ui, theme);
            return Outcome::Invalid;
        }
        let ready = self.can_apply();
        // Number fields release focus on Enter or Escape. egui can clear
        // it before this pass starts, so remember the previous pass too.
        let editing = self.editing || ui.ctx().text_edit_focused();
        if !editing && ui.is_enabled() && !egui::Popup::is_any_open(ui.ctx()) {
            self.shortcuts(ui);
        }
        self.validate(arena);
        self.layout(ui, theme, arena);
        self.editing = ui.ctx().text_edit_focused();
        if editing || self.editing {
            ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Enter);
                i.consume_key(Modifiers::NONE, Key::Escape);
            });
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.adjusting = false;
            if let Some(before) = self.dragging.take() {
                if before.regions != self.plan.regions {
                    self.record(before);
                }
                self.proof.stop_drag();
                ui.ctx().request_repaint();
            }
        }
        self.validate(arena);
        if ready != self.can_apply() {
            ui.ctx().request_repaint();
        }
        if self.can_apply() {
            Outcome::Open
        } else {
            Outcome::Invalid
        }
    }

    fn problem(&self, ui: &mut Ui, theme: &Theme) {
        let problem = self.error.as_ref().or_else(|| {
            self.checked
                .as_ref()
                .and_then(|result| result.as_ref().err())
        });
        if let Some(error) = problem {
            ui.add(egui::Label::new(egui::RichText::new(error).color(theme.warning())).wrap());
        }
    }

    fn shortcuts(&mut self, ui: &Ui) {
        let modifiers = ui.input(|i| i.modifiers);
        let key = |k| ui.input_mut(|i| i.consume_key(modifiers, k));
        if modifiers == Modifiers::NONE
            && (self.pairing.is_some() || self.dragging.is_some() || self.schedule.playing())
            && key(Key::Escape)
        {
            if self.pairing.is_some() {
                self.cancel_pair();
            } else if let Some(before) = self.dragging.take() {
                self.restore(before);
            } else {
                self.schedule.stop();
            }
            ui.ctx().request_repaint();
        } else if modifiers.command && !modifiers.alt && !ui.input(|i| i.pointer.primary_down()) {
            if key(Key::Z) {
                if modifiers.shift {
                    self.redo();
                } else {
                    self.undo();
                }
                ui.ctx().request_repaint();
            } else if key(Key::Y) {
                self.redo();
                ui.ctx().request_repaint();
            }
        }
    }

    fn validate(&mut self, arena: &Arena) {
        if self.checked.is_none() {
            self.checked = Some(self.plan.validate(arena));
            self.schedule.limit = self.plan.frame_limit(arena) as u32;
        }
    }

    fn region(&self) -> &Region {
        &self.plan.regions[self.selected.region]
    }

    fn region_mut(&mut self) -> &mut Region {
        &mut self.plan.regions[self.selected.region]
    }

    fn guide(&self) -> Option<Guide> {
        self.region().guides.get(self.selected.guide).copied()
    }

    fn mask(&self, last: bool) -> &[Point] {
        if last {
            &self.region().last_mask
        } else {
            &self.region().first_mask
        }
    }

    fn mask_mut(&mut self, last: bool) -> &mut Vec<Point> {
        if last {
            &mut self.region_mut().last_mask
        } else {
            &mut self.region_mut().first_mask
        }
    }

    fn whole(&self) -> bool {
        let back = &self.plan.regions[0];
        back.first_mask.is_empty() && back.last_mask.is_empty()
    }

    fn change_tool(&mut self, tool: Tool) {
        self.selected.tool = tool;
        self.proof.stop_drag();
        self.schedule.stop();
        self.error = None;
        if tool == Tool::Preview && self.reviewed.is_none() {
            self.zoom(0);
        }
        if tool == Tool::Preview
            && self.schedule.valid()
            && (self.schedule.frame < self.schedule.first + self.schedule.stride
                || self.schedule.frame == self.schedule.last)
        {
            self.schedule
                .move_to(self.schedule.first + self.schedule.stride);
        }
    }

    fn changed(&mut self) {
        self.proof.invalidate();
        self.schedule.stop();
        self.reviewed = None;
        self.checked = None;
        self.error = None;
    }

    // A continuous slider or numeric scrub is one correction.
    fn adjust(&mut self) {
        if self.adjusting {
            self.changed();
        } else {
            self.remember();
            self.adjusting = true;
        }
    }

    fn snapshot(&self) -> Before {
        Before {
            timing: (self.schedule.stride, self.schedule.timing),
            regions: self.plan.regions.clone(),
            selection: self.selected,
        }
    }

    // Undo and redo share a 32-step limit. A gesture keeps one extra
    // pending set of controls until release. No pixels enter history.
    fn record(&mut self, before: Before) {
        self.redo.clear();
        if self.history.len() >= 32 {
            self.history.pop_front();
        }
        self.history.push_back(before);
    }

    fn remember(&mut self) {
        self.proof.stop_drag();
        self.adjusting = false;
        self.record(self.snapshot());
        self.changed();
    }

    fn restore(&mut self, before: Before) {
        self.plan.regions = before.regions;
        self.selected = before.selection;
        if self.schedule.stride != before.timing.0 {
            self.schedule.expose(before.timing.0);
        }
        self.schedule.timing = before.timing.1;
        self.pairing = None;
        self.adjusting = false;
        self.proof.stop_drag();
        self.changed();
        if self.selected.tool == Tool::Preview {
            self.zoom(0);
        }
    }

    fn cancel_pair(&mut self) {
        self.pairing = None;
        self.selected.last = false;
    }

    fn undo(&mut self) {
        if self.pairing.is_some() {
            self.cancel_pair();
        } else if self.dragging.is_none()
            && let Some(before) = self.history.pop_back()
        {
            self.redo.push(self.snapshot());
            self.restore(before);
        }
    }

    fn redo(&mut self) {
        if self.pairing.is_none()
            && self.dragging.is_none()
            && let Some(next) = self.redo.pop()
        {
            self.history.push_back(self.snapshot());
            self.restore(next);
        }
    }

    fn select_region(&mut self, index: usize) {
        self.selected.region = index;
        self.selected.guide = 0;
        self.selected.last = false;
        self.proof.stop_drag();
        self.pairing = None;
    }

    fn add_region(&mut self) {
        if self.plan.regions.len() >= MAX_REGIONS {
            return;
        }
        self.remember();
        self.plan.regions.push(Region::default());
        self.select_region(self.plan.regions.len() - 1);
        self.change_tool(Tool::Masks);
    }

    fn remove_region(&mut self) {
        if self.plan.regions.len() <= 1 {
            return;
        }
        self.remember();
        self.plan.regions.remove(self.selected.region);
        self.select_region(self.selected.region.min(self.plan.regions.len() - 1));
    }

    fn move_region(&mut self, index: usize) {
        let current = self.selected.region;
        if current == index
            || index >= self.plan.regions.len()
            || (self.whole() && current.min(index) == 0)
        {
            return;
        }
        self.remember();
        self.plan.regions.swap(current, index);
        self.selected.region = index;
    }

    fn start_pair(&mut self) {
        if self.region().guides.len() >= MAX_GUIDES {
            return;
        }
        self.change_tool(Tool::Match);
        self.selected.last = false;
        self.pairing = Some(Pairing::First);
    }

    fn place_partner(&mut self, last: bool, point: Point) {
        match (self.pairing, last) {
            (Some(Pairing::First), false) => {
                self.pairing = Some(Pairing::Last(point));
                self.selected.last = true;
            }
            (Some(Pairing::Last(from)), true) => {
                self.remember();
                self.region_mut().guides.push(Guide {
                    from,
                    to: point,
                    offset: [0.; 2],
                });
                self.selected.guide = self.region().guides.len() - 1;
                self.pairing = None;
            }
            _ => {}
        }
    }

    fn remove_pair(&mut self) {
        if self.guide().is_some() {
            self.remember();
            let index = self.selected.guide;
            self.region_mut().guides.remove(index);
            self.selected.guide = index.min(self.region().guides.len().saturating_sub(1));
        }
    }

    fn replace_guide(&mut self, guide: Guide) {
        let Some(current) = self.guide() else {
            return;
        };
        if current != guide {
            self.remember();
            let index = self.selected.guide;
            self.region_mut().guides[index] = guide;
        }
    }

    fn add_vertex(&mut self, last: bool, point: Point) {
        let points = self.mask(last);
        if points.len() < MAX_VERTICES && !points.contains(&point) {
            self.remember();
            self.mask_mut(last).push(point);
        }
    }
}
