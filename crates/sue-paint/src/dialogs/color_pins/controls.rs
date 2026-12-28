//! Controls remain reachable in touch Studio and short windows.
use super::*;
use sue_picture::doc::swatches;
use sue_wm::ui as wm;

pub(super) fn number(
    ui: &mut Ui,
    theme: &Theme,
    key: &str,
    label: &str,
    v: &mut u32,
    min: u32,
    max: u32,
) -> bool {
    let mut value = f64::from(*v);
    let width = theme.space(wm::Space::P48) + theme.space(wm::Space::P16);
    let changed = ui
        .allocate_ui_with_layout(
            egui::vec2(width, theme.space(wm::Space::P48)),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                note(ui, label, theme);
                wm::number_field(key, &mut value)
                    .label(label)
                    .width(width)
                    .decimals(0)
                    .range(f64::from(min)..=f64::from(max))
                    .show(ui, theme)
                    .changed()
            },
        )
        .inner;
    if changed {
        *v = (value.round() as u32).clamp(min, max);
    }
    changed
}

fn reason(p: Problem) -> String {
    match p {
        Problem::Ink => tr!("color-pins-on-line"),
        Problem::Outside => tr!("color-pins-outside"),
        Problem::Lost => tr!("color-pins-lost"),
        Problem::Conflict => tr!("color-pins-conflict"),
        Problem::Ambiguous => tr!("color-pins-uncertain"),
    }
}

impl Review {
    pub(super) fn navigation(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let count = self.run.drawings().len();
        let mut next = self.current;
        let mut focus = None;
        ui.horizontal_wrapped(|ui| {
            if wm::button("color-prev", &tr!("color-pins-prev"))
                .enabled(next > 0)
                .show(ui, theme)
                .clicked()
            {
                next = next.saturating_sub(1);
            }
            if wm::button("color-next", &tr!("color-pins-next"))
                .enabled(next + 1 < count)
                .show(ui, theme)
                .clicked()
            {
                next = (next + 1).min(count - 1);
            }
            let mut pos = next as u32 + 1;
            if number(
                ui,
                theme,
                "color-pos",
                &tr!("color-pins-drawing"),
                &mut pos,
                1,
                count as u32,
            ) {
                next = pos as usize - 1;
            }
            if self.run.drawings().iter().any(pins::Drawing::uncertain)
                && wm::button("color-next-error", &tr!("color-pins-review"))
                    .show(ui, theme)
                    .clicked()
            {
                next = (1..=count)
                    .map(|offset| (next + offset) % count)
                    .find(|&i| self.run.drawings()[i].uncertain())
                    .unwrap_or(next);
                let hits = &self.run.drawings()[next].hits;
                let id = hits
                    .iter()
                    .find_map(|h| h.open_outline_id)
                    .or_else(|| hits.iter().find(|h| h.problem.is_some()).map(|h| h.id));
                focus = hits
                    .iter()
                    .find(|hit| Some(hit.id) == id && hit.open_outline_id.is_some())
                    .map(|hit| [hit.x, hit.y]);
                self.select(arena, id);
                self.tool = Tool::Move;
            }
        });
        let d = &self.run.drawings()[next];
        note(
            ui,
            &tr!(
                "color-pins-current",
                frame = d.frame + 1,
                name = d.name.as_str()
            ),
            theme,
        );
        if d.hits.iter().any(|h| h.open_outline_id.is_some()) {
            note(ui, &tr!("color-pins-open-outline"), theme);
        }
        if self.current != next {
            self.current = next;
            self.view.invalidate();
        }
        if let Some(point) = focus {
            self.view.locate(point);
        }
    }

    pub(super) fn color_tools(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui.horizontal_wrapped(|ui| {
            let mut changed =
                sue_wm::color_button(ui, "color-pins-color", &mut self.color, true, theme).changed;
            if changed {
                self.swatch = None;
            }
            let swatches = swatches::list(arena);
            if !swatches.is_empty() {
                let mut labels = vec![tr!("color-pins-custom")];
                labels.extend(swatches.iter().map(|&id| {
                    arena
                        .get_by_id(id)
                        .map(|e| e.name().to_owned())
                        .unwrap_or_default()
                }));
                let mut index = swatches
                    .iter()
                    .position(|&id| Some(id) == self.swatch)
                    .map_or(0, |i| i + 1);
                if wm::dropdown("color-pins-palette", &mut index, &labels)
                    .label(&tr!("color-pins-palette"))
                    .show(ui, theme)
                    .changed()
                {
                    self.swatch = index.checked_sub(1).and_then(|i| swatches.get(i).copied());
                    if let Some(rgba) = self.swatch.and_then(|id| pins::project_rgba(arena, id)) {
                        self.color = rgba;
                    }
                    changed = true;
                }
            }
            if changed && matches!(self.tool, Tool::Add | Tool::Sweep) {
                self.select(arena, None);
            }
            if changed && let Some(id) = self.selected {
                let mut updated = self.run.pins().clone();
                if let Some(pin) = updated.pins.iter_mut().find(|p| p.id == id && !p.exclude) {
                    pin.color = self.color;
                    pin.swatch = self.swatch;
                    self.change(updated);
                }
            }
            let sweep_hint = tr!("color-pins-guide-sweep");
            for (tool, salt, label) in [
                (Tool::Add, "pins-add", tr!("color-pins-add")),
                (Tool::Sweep, "pins-sweep", tr!("color-pins-sweep")),
                (Tool::Exclude, "pins-exclude", tr!("color-pins-exclude")),
                (Tool::Move, "pins-move", tr!("color-pins-move")),
                (Tool::Pan, "pins-pan", tr!("color-pins-pan")),
            ] {
                let chosen = self.tool == tool && (tool != Tool::Add || self.selected.is_none());
                if wm::toggle_button(salt, &label, chosen)
                    .enabled(tool != Tool::Move || self.selected.is_some())
                    .hint(if tool == Tool::Sweep { &sweep_hint } else { "" })
                    .show(ui, theme)
                    .clicked()
                {
                    self.tool = tool;
                    if matches!(tool, Tool::Add | Tool::Sweep | Tool::Exclude) {
                        self.select(arena, None);
                    }
                }
            }
            if wm::button("color-zoom-out", &tr!("color-pins-zoom-out"))
                .show(ui, theme)
                .clicked()
            {
                self.view.zoom(0.667);
            }
            if wm::button("color-zoom-in", &tr!("color-pins-zoom-in"))
                .show(ui, theme)
                .clicked()
            {
                self.view.zoom(1.5);
            }
            if wm::button("color-fit", &tr!("color-pins-fit"))
                .show(ui, theme)
                .clicked()
            {
                self.view.reset();
            }
            if wm::toggle_button("color-show", &tr!("color-pins-ink"), self.original)
                .show(ui, theme)
                .clicked()
            {
                self.original = !self.original;
            }
            if wm::button("color-proof", &tr!("color-pins-all-layers"))
                .enabled(
                    self.run.ready()
                        && self.error.is_none()
                        && self.rejected_limit.is_none()
                        && !self.marks_only
                        && !self.view.sweep.active(),
                )
                .show(ui, theme)
                .clicked()
            {
                self.enter_proof(arena);
            }
        });
    }

    pub(super) fn selection_tools(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui.horizontal_wrapped(|ui| {
            let pins = &self.run.pins().pins;
            let mut labels = vec![tr!("color-pins-new")];
            labels.extend(pins.iter().map(|pin| {
                if pin.exclude {
                    tr!("color-pins-block", id = pin.id)
                } else {
                    tr!("color-pins-pin", id = pin.id)
                }
            }));
            let mut index = pins
                .iter()
                .position(|p| Some(p.id) == self.selected)
                .map_or(0, |i| i + 1);
            if wm::dropdown("color-which", &mut index, &labels)
                .label(&tr!("color-pins-selected"))
                .show(ui, theme)
                .changed()
            {
                let id = index.checked_sub(1).and_then(|i| pins.get(i)).map(|p| p.id);
                self.select(arena, id);
                self.tool = if id.is_none() { Tool::Add } else { Tool::Move };
            }
            if wm::button("color-undo", &tr!("color-pins-undo"))
                .enabled(!self.history.is_empty())
                .show(ui, theme)
                .clicked()
            {
                self.undo_pin_edit(arena);
            }
            if let Some(id) = self.selected {
                let ink = self.run.drawings()[self.current].ink;
                let mut updated = self.run.pins().clone();
                if let Some(pin) = updated.pins.iter_mut().find(|p| p.id == id)
                    && pin.marks.len() > 1
                    && pin.marks.iter().any(|m| m.ink == ink)
                    && wm::button("color-revert", &tr!("color-pins-revert"))
                        .show(ui, theme)
                        .clicked()
                {
                    pin.marks.retain(|m| m.ink != ink);
                    self.change(updated.clone());
                }
                if wm::button("color-remove", &tr!("color-pins-remove"))
                    .hint(&tr!("color-pins-remove-hint"))
                    .show(ui, theme)
                    .clicked()
                {
                    updated.pins.retain(|p| p.id != id);
                    self.select(arena, None);
                    self.tool = Tool::Add;
                    self.error = None;
                    self.change(updated);
                    if Pins::read(arena, self.folder).is_some_and(|p| p.get(id).is_some()) {
                        self.clear_notice = Some(tr!("color-pins-remove-kept"));
                    }
                } else if self.history.is_empty() {
                    self.remove_fills(ui, theme, arena, id);
                }
            }
            let selected = self.run.drawings()[self.current]
                .hits
                .iter()
                .find(|h| Some(h.id) == self.selected);
            let opening = selected.is_some_and(|h| h.open_outline_id.is_some());
            if self.tool == Tool::Move && !opening {
                note(ui, &tr!("color-pins-guide-move"), theme);
            }
            if let Some(hit) = selected.filter(|_| !opening) {
                if let Some(problem) = hit.problem {
                    note(ui, &reason(problem), theme);
                } else if self.run.pins().get(hit.id).is_some_and(|p| !p.exclude) {
                    note(
                        ui,
                        &tr!(
                            "color-pins-score",
                            score = (100. * hit.score).round() as u32
                        ),
                        theme,
                    );
                }
            }
        });
        if self.tool == Tool::Sweep && !self.original {
            // Keep this out of the button row. A wrapped hint must not
            // take over a button's hit area on a narrow touch screen.
            if self.run.pins().pins.len() == pins::MAX_PINS {
                note(ui, &tr!("color-pins-full"), theme);
            } else if let Some(message) = &self.view.sweep.notice {
                note(ui, message, theme);
            } else if self.run.pins().pins.is_empty() {
                note(ui, &tr!("color-pins-guide-sweep"), theme);
            }
        }
    }

    pub(super) fn settings(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        ui.horizontal_wrapped(|ui| {
            let (mut from, mut to) = (self.first + 1, self.last + 1);
            let mut changed = number(
                ui,
                theme,
                "color-from",
                &tr!("color-pins-from"),
                &mut from,
                1,
                self.length,
            );
            changed |= number(
                ui,
                theme,
                "color-through",
                &tr!("color-pins-through"),
                &mut to,
                1,
                self.length,
            );
            let mut reverse = self.reverse;
            if wm::toggle_button("color-reverse", &tr!("color-pins-backward"), self.reverse)
                .show(ui, theme)
                .clicked()
            {
                reverse = !reverse;
                changed = true;
            }
            if changed {
                self.rescan(arena, from.min(to) - 1, to.max(from) - 1, reverse);
            }
            let mut gap = self.run.pins().gap;
            if number(
                ui,
                theme,
                "color-gap",
                &tr!("color-pins-gap"),
                &mut gap,
                0,
                3,
            ) {
                let mut updated = self.run.pins().clone();
                updated.gap = gap;
                self.change(updated);
            }
            if wm::checkbox("color-marks", &tr!("color-pins-only"), self.marks_only)
                .show(ui, theme)
                .clicked()
            {
                self.marks_only = !self.marks_only;
                if self.run.current(arena)
                    && (self.run.ready() || (self.marks_only && self.run.can_save_marks()))
                {
                    self.error = None;
                }
                ui.ctx().request_repaint();
            }
        });
    }
}
