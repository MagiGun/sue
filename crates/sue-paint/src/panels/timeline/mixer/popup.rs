//! The effects of a strip: one button on it, and a popup with a bar for
//! each value.

use sue_wm::ui::ScrollView;

use super::*;

/// What a value is called.
pub(super) fn name(effect: &str) -> String {
    match effect {
        effects::LOW_CUT => tr!("mixer-low-cut"),
        effects::LOW => tr!("mixer-eq-low"),
        effects::MID => tr!("mixer-eq-mid"),
        effects::HIGH => tr!("mixer-eq-high"),
        effects::COMPRESSOR => tr!("mixer-compressor"),
        effects::REVERB => tr!("mixer-reverb"),
        _ => tr!("mixer-reverb-size"),
    }
}

/// A key or the wheel moves a bar from `from` to `to`. Low Cut has nothing
/// between off and its lowest frequency, so one step goes all the way.
fn step_over(effect: &str, from: f64, to: f64) -> f64 {
    let gap = 0.0..effects::LOWEST_CUT;
    if effect != effects::LOW_CUT || !gap.contains(&to) {
        to
    } else if from == 0.0 && to > 0.0 {
        effects::LOWEST_CUT
    } else if from == effects::LOWEST_CUT {
        0.0
    } else {
        to
    }
}

impl Shown<'_> {
    /// The button, lit while an effect is on, and its popup.
    pub(super) fn effects_button(
        &self,
        ui: &mut Ui,
        place: Rect,
        strip: &str,
        asks: &mut Vec<Ask>,
        theme: &Theme,
    ) {
        let kept = self.strip.effects(self.sequence);
        let label = tr!("mixer-effects-button");
        let button = wm_ui::toggle_button(self.salt("mixer-effects"), &label, kept.on())
            .hint(&tr!("mixer-effects-of", name = strip))
            .show_at(ui, place, theme);
        if button.clicked() {
            asks.push(Ask::Effects(self.strip, !self.effects));
        }
        if !self.effects {
            return;
        }
        let id = button.id.with("popup");
        let mut open = true;
        wm_ui::popover(ui.ctx(), id, button.rect, &mut open, theme, |ui| {
            let screen = ui.ctx().content_rect();
            let pad = theme.space(Space::P16);
            ui.set_width((theme.space(Space::P48) * 5.0).min(screen.width() - pad * 2.0));
            ScrollView::vertical(id)
                .max_height(screen.height() - pad * 3.0)
                .auto_shrink(false, true)
                .show(ui, theme, |ui| self.effect_bars(ui, &kept, asks, theme));
        });
        if !open {
            asks.push(Ask::Effects(self.strip, false));
        }
    }

    fn effect_bars(&self, ui: &mut Ui, kept: &Effects, asks: &mut Vec<Ask>, theme: &Theme) {
        let locked = self.strip.locked(self.sequence);
        let mut bar = |ui: &mut Ui, effect: &'static str, enabled: bool| {
            let enabled = enabled && !locked;
            let before = effects::clean(effect, self.value(effect, kept.get(effect)));
            let mut value = before;
            let label = name(effect);
            let (unit, decimals, step) = match effect {
                effects::LOW_CUT => ("Hz", 0, 5.0),
                effects::LOW | effects::MID | effects::HIGH => ("dB", 1, 0.5),
                _ => ("%", 0, 1.0),
            };
            let slider = wm_ui::slider(effect, &mut value, effects::range(effect))
                .suffix(unit)
                .decimals(decimals)
                .step(step)
                .default_value(effects::rest(effect))
                .enabled(enabled);
            let response = wm_ui::property_grid().slider(ui, theme, &label, slider);
            // The first click of the two begins to type, so the second one
            // meets another control in the same place.
            let twice = enabled
                && ui.input(|input| {
                    let pointer = &input.pointer;
                    pointer.button_double_clicked(egui::PointerButton::Primary)
                        && pointer
                            .interact_pos()
                            .is_some_and(|at| response.rect.contains(at))
                });
            if twice {
                response.surrender_focus();
                asks.push(Ask::Set(self.strip, effect, effects::rest(effect)));
            } else {
                if !response.dragged() {
                    value = step_over(effect, before, value);
                }
                self.ask(&response, effect, value, asks);
            }
        };
        ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
        bar(ui, effects::LOW_CUT, true);
        wm_ui::heading(ui, &tr!("mixer-equalizer"), theme);
        for band in [effects::LOW, effects::MID, effects::HIGH] {
            bar(ui, band, true);
        }
        wm_ui::divider(ui, theme);
        bar(ui, effects::COMPRESSOR, true);
        wm_ui::divider(ui, theme);
        bar(ui, effects::REVERB, true);
        let room = self.value(effects::REVERB, kept.get(effects::REVERB)) > 0.0;
        bar(ui, effects::SIZE, room);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_cut_steps_from_off_to_its_lowest_and_back() {
        let step =
            |from, to| effects::clean(effects::LOW_CUT, step_over(effects::LOW_CUT, from, to));
        assert_eq!(step(0.0, 5.0), 40.0);
        assert_eq!(step(40.0, 45.0), 45.0);
        assert_eq!(step(45.0, 40.0), 40.0);
        assert_eq!(step(40.0, 35.0), 0.0);
        assert_eq!(step(0.0, 0.0), 0.0);
        // Typed.
        assert_eq!(step(80.0, 30.0), 40.0);
        assert_eq!(step(80.0, 0.0), 0.0);
        assert_eq!(step_over(effects::MID, 0.0, 0.5), 0.5);
    }
}
