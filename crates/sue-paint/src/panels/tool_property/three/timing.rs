//! Shared posing controls for an isolated model and a selected World member.

use super::{Density, Icon, TextRole, Theme, Ui, ui};
use crate::anim::motion::{Ease, figure};
use sue_core::{Arena, EntityId, Time};

pub(in crate::panels::tool_property) fn show(
    ui: &mut Ui,
    theme: &Theme,
    arena: &Arena,
    layer: EntityId,
    time: Time,
    frame: u32,
) -> Option<&'static str> {
    let keys = figure::timing(arena, layer, time)?;
    let writable = figure::editable(arena, layer);
    let mut command = None;
    ui.label(
        egui::RichText::new(tr!("figure-key-active", frame = frame + 1))
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    )
    .on_hover_text(tr!("figure-key-help"));
    let mut options = vec![
        tr!("keyframe-smooth"),
        tr!("keyframe-linear"),
        tr!("keyframe-hold"),
    ];
    let mut selected = if let Some(ease) = keys.here
        && !keys.mixed
    {
        Ease::ALL.iter().position(|&e| e == ease)?
    } else {
        options.push(if keys.mixed {
            tr!("figure-key-mixed")
        } else {
            tr!("figure-key-tween")
        });
        options.len() - 1
    };
    let density = Density::of(ui);
    let icon_width = ui::icon_button("pose-button", Icon::ChevronLeft, "")
        .size(density)
        .x;
    let spare = ui.available_width() - 3. * (icon_width + ui.spacing().item_spacing.x);
    let width = if spare >= 81. {
        spare
    } else {
        (ui.available_width() - icon_width - ui.spacing().item_spacing.x).max(80.)
    };
    ui.horizontal_wrapped(|ui| {
        if ui::icon_button("previous-pose", Icon::ChevronLeft, &tr!("figure-key-prev"))
            .enabled(keys.previous.is_some())
            .show(ui, theme)
            .clicked()
        {
            command = Some("figure.key.previous");
        }
        if ui::icon_button("next-pose", Icon::ChevronRight, &tr!("figure-key-next"))
            .enabled(keys.next.is_some())
            .show(ui, theme)
            .clicked()
        {
            command = Some("figure.key.next");
        }
        if ui::input::dropdown_wheel_on_focus(ui, |ui| {
            ui::dropdown(("pose-ease", layer), &mut selected, &options)
                .width(width)
                .label(&tr!("figure-key-interpolation"))
                .enabled(writable && keys.here.is_some())
                .show(ui, theme)
        })
        .changed()
            && selected < Ease::ALL.len()
        {
            command = Some(["figure.key.smooth", "figure.key.linear", "figure.key.hold"][selected]);
        }
        if ui::icon_button("remove-pose", Icon::Delete, &tr!("figure-key-remove"))
            .enabled(writable && keys.here.is_some())
            .show(ui, theme)
            .clicked()
        {
            command = Some("figure.key.remove");
        }
    });
    command
}
