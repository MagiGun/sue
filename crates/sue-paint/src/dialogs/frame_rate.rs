//! Shared by New, the timeline dialogs and movie export.
//! The decimal labels are display names. Selection always carries a Rate.

use egui::{Key, Modifiers, Ui};
use sue_core::Rate;
use sue_wm::Theme;
use sue_wm::ui::{
    Button, Density, FormGrid, Space, Tip, button, dropdown, input, popover, text_field, tooltip,
};

use super::fill::{Reads, number};

const FRACTIONAL: [(Rate, usize); 3] = [
    (Rate::FPS_23_976, 3),
    (Rate::FPS_29_97, 2),
    (Rate::FPS_59_94, 2),
];

fn choices(rate: Rate) -> Vec<(Rate, String)> {
    let whole = if rate.denominator() == 1 {
        rate
    } else {
        Rate::new(rate.timecode_base(), 1)
    };
    let mut options = vec![(whole, tr!("timeline-rate-whole"))];
    for (preset, digits) in FRACTIONAL {
        let value = sue_lang::number(preset.as_f64(), digits);
        options.push((preset, tr!("timeline-rate-fps", value = value)));
    }
    // A different exact fraction can even round to the same short decimal.
    // Keep its own entry so opening the list never substitutes a preset.
    if !options.iter().any(|(r, _)| *r == rate) {
        options.push((rate, tr!("timeline-rate-fps", value = rate.to_string())));
    }
    options
}

// Validate the two components before Rate::new reduces them. In particular,
// 2997/100 must stay distinct from the 29.97 broadcast preset.
fn fraction(text: &str, max: u32) -> Option<Rate> {
    let parse = |part: &str| {
        let part = part.trim();
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<u32>().ok().filter(|&n| n > 0)
    };
    let (top, bottom) = text.split_once('/')?;
    let (n, d) = (parse(top)?, parse(bottom)?);
    (n >= d && u64::from(n) <= u64::from(max) * u64::from(d)).then(|| Rate::new(n, d))
}

#[derive(Clone, Default)]
struct Draft {
    source: (u32, u32),
    pass: u64,
    text: String,
    opening: bool,
}

// The editor owns its text until Apply. A hidden row, a closed dialog or a
// change of source rate discards it, even if the same control ID is reused.
fn custom(ui: &Ui, opener: &egui::Response, rate: Rate, max: u32, theme: &Theme) -> Option<Rate> {
    let id = opener.id.with("fraction");
    let pass = ui.ctx().cumulative_pass_nr();
    let source = (rate.numerator(), rate.denominator());
    let previous = ui
        .data_mut(|data| data.remove_temp::<Draft>(id))
        .filter(|draft| draft.pass + 1 == pass && draft.source == source);
    let mut draft = if opener.clicked() {
        if previous.is_some() {
            return None;
        }
        Draft {
            source,
            pass,
            text: format!("{}/{}", source.0, source.1),
            opening: true,
        }
    } else {
        previous?
    };
    // Escape and Enter here must never also dismiss the containing dialog.
    if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
        opener.request_focus();
        return None;
    }
    let enter = !draft.opening && ui.input(|input| input.key_pressed(Key::Enter));
    let density = Density::of(ui);
    let mut result = None;
    let mut cancel = false;
    let mut open = true;
    popover(ui.ctx(), id, opener.rect, &mut open, theme, |ui| {
        let unit = theme.space(Space::P8);
        let room = ui.ctx().content_rect().width() - 4.0 * unit;
        ui.set_width((31.0 * unit).min(room).max(2.0 * density.control_height()));
        density.scope(ui, |ui| {
            let name = tr!("timeline-rate-fraction");
            ui.label(&name);
            let field = text_field("fraction", &mut draft.text)
                .label(&name)
                .show(ui, theme);
            let parsed = fraction(&draft.text, max);
            let entered = enter && (field.has_focus() || field.lost_focus());
            if draft.opening || (entered && parsed.is_none()) {
                field.request_focus();
                let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
                if draft.opening {
                    state.clear_undoer();
                }
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::select_all_str(&draft.text)));
                state.store(ui.ctx(), field.id);
                // egui clears focus outside the click that opened the popup.
                draft.opening = draft.opening
                    && (ui.is_sizing_pass() || ui.input(|i| i.pointer.any_released()));
                if draft.opening {
                    ui.ctx().request_repaint();
                }
            }
            let color = if parsed.is_some() {
                theme.text_muted()
            } else {
                theme.danger()
            };
            let help = tr!("timeline-rate-fraction-range", max = max);
            ui.add(egui::Label::new(egui::RichText::new(help).color(color)).wrap());
            ui.horizontal_wrapped(|ui| {
                let apply = button("apply", &tr!("timeline-rate-apply"))
                    .primary()
                    .enabled(parsed.is_some())
                    .show(ui, theme);
                if apply.clicked() || entered {
                    result = parsed;
                }
                cancel = button("cancel", &tr!("cancel")).show(ui, theme).clicked();
            });
        });
    });
    ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
    if result.is_some() || cancel {
        opener.request_focus();
    } else if open {
        draft.pass = pass;
        ui.data_mut(|data| data.insert_temp(id, draft));
    }
    result
}

fn inline_width(ui: &Ui, opener: &Button<'_>, theme: &Theme) -> Option<f32> {
    let density = Density::of(ui);
    let remaining = ui.available_width()
        - opener.size(ui.painter(), theme, density).x
        - ui.spacing().item_spacing.x;
    let minimum = (density.control_height() * 3.0).max(14.0 * theme.space(Space::P8));
    (remaining >= minimum).then(|| remaining.floor())
}

fn picker(
    ui: &mut Ui,
    scope: egui::Id,
    opener: Button<'_>,
    rate: &mut Rate,
    max: u32,
    theme: &Theme,
) -> egui::Response {
    let options = choices(*rate);
    let labels: Vec<_> = options.iter().map(|(_, name)| name.as_str()).collect();
    let mut selected = options.iter().position(|(r, _)| *r == *rate).unwrap_or(0);
    let name = tr!("timeline-rate-preset");
    let width = inline_width(ui, &opener, theme).unwrap_or_else(|| ui.available_width());
    let group = egui::UiBuilder::new()
        .scope_id(scope)
        .layout(ui.layout().with_main_wrap(true));
    let (mut response, opener) = ui
        .scope_builder(group, |ui| {
            // Scrolling past this row in a phone sheet should never retime a shot.
            let preset = input::dropdown_wheel_on_focus(ui, |ui| {
                dropdown("preset", &mut selected, &labels)
                    .enter_accepts_form()
                    .label(&name)
                    .width(width)
                    .show(ui, theme)
            });
            (preset, opener.show(ui, theme))
        })
        .inner;
    if response.changed() {
        *rate = if selected == 0 {
            Rate::new(options[0].0.numerator().min(max), 1)
        } else {
            options[selected].0
        };
    }
    if let Some(next) = custom(ui, &opener, *rate, max, theme)
        && next != *rate
    {
        *rate = next;
        response.mark_changed();
    }
    let help = if rate.denominator() == 1 {
        tr!("timeline-rate-help")
    } else {
        tr!("timeline-rate-exact", value = rate.to_string())
    };
    tooltip(response, &Tip::new(&name).help(&help), theme)
}

/// Keep integer typing, stepping and scrubbing on the original row.
/// On narrow forms the list gets its own line below the number box.
pub(super) fn row(
    form: &mut FormGrid<'_, '_>,
    salt: &str,
    rate: &mut Rate,
    theme: &Theme,
) -> egui::Response {
    row_up_to(form, salt, rate, 120, theme)
}

/// Movie encoders support the original whole-number range up to 240 fps.
pub(super) fn row_up_to(
    form: &mut FormGrid<'_, '_>,
    salt: &str,
    rate: &mut Rate,
    max: u32,
    theme: &Theme,
) -> egui::Response {
    let name = super::bare(tr!("frame-rate-2"));
    // Keep focus when switching to a fraction moves the picker from the
    // line below the whole-number box to the space that box occupied.
    let scope = form.ui().scope_id().with((salt, "frame-rate"));
    let label = tr!("custom-ellipsis");
    let opener = button("custom", &label);
    let line = form.row(&name, |ui| {
        if rate.denominator() == 1 {
            let mut fps = rate.as_f64();
            let reads = Reads {
                range: 1.0..=f64::from(max),
                decimals: 0,
                suffix: &tr!("fps"),
            };
            if number(ui, salt, &mut fps, &reads, &name, theme) {
                *rate = Rate::new((fps as u32).clamp(1, max), 1);
            }
            inline_width(ui, &opener, theme)?;
        }
        Some(picker(ui, scope, opener.clone(), rate, max, theme))
    });
    line.inner
        .unwrap_or_else(|| form.wide(|ui| picker(ui, scope, opener, rate, max, theme)))
}

#[cfg(test)]
mod tests;
