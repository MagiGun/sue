use super::*;
use sue_wm::ui as wm;

#[derive(Clone)]
pub(super) struct Clear {
    pub(super) pin: u32,
    pub(super) count: usize,
}

impl Review {
    pub(super) fn saving_only(&self) -> bool {
        self.marks_only || (self.run.pins().pins.is_empty() && !self.history.is_empty())
    }

    // Build the edit only on request. A large drawing can have many masks,
    // and inspecting them all on every UI frame would stall the preview.
    pub(super) fn inspect_clear(&self, arena: &Arena, id: u32) -> Result<Clear, String> {
        if pins::Pins::read(arena, self.folder).as_ref() != Some(self.run.pins()) {
            return Err(tr!("color-pins-save-first"));
        }
        let (_, count) = self.run.clear_generated_fills(arena, id)?;
        Ok(Clear { pin: id, count })
    }

    pub(super) fn remove_fills(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena, id: u32) {
        if wm::button("pins-clear-check", &tr!("color-pins-clear-preview"))
            .enabled(
                !self.view.sweep.active() && self.error.is_none() && self.rejected_limit.is_none(),
            )
            .hint(&tr!("color-pins-clear-hint"))
            .show(ui, theme)
            .clicked()
        {
            self.clear_notice = None;
            match self.inspect_clear(arena, id) {
                Ok(clear) => self.clearing = Some(clear),
                Err(msg) => self.clear_notice = Some(msg),
            }
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn confirm_clear(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let Some(clear) = self.clearing.as_ref() else {
            return Outcome::Invalid;
        };
        note(
            ui,
            &tr!(
                "color-pins-clear-review",
                pin = clear.pin,
                count = clear.count,
                start = self.first + 1,
                end = self.last + 1
            ),
            theme,
        );
        note(ui, &tr!("color-pins-clear-kept"), theme);
        if self.run.drawings().iter().any(|d| d.repeated) {
            note(ui, &tr!("color-pins-hold"), theme);
        }
        if wm::button("pins-clear-back", &tr!("color-pins-clear-back"))
            .show(ui, theme)
            .clicked()
        {
            self.clearing = None;
            ui.ctx().request_repaint();
            return Outcome::Invalid;
        }
        Outcome::Open
    }

    pub(super) fn clear_edit(&self, arena: &Arena) -> Result<sue_picture::doc::Edit, String> {
        let c = self
            .clearing
            .as_ref()
            .ok_or_else(|| tr!("color-pins-invalid"))?;
        let (edit, count) = self.run.clear_generated_fills(arena, c.pin)?;
        if count != c.count {
            return Err(tr!("color-pins-changed"));
        }
        Ok(edit)
    }
}
