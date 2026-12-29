//! Tool Property for the Text tool.

use egui::Ui;
use sue_wm::Theme;
use sue_wm::ui::{Space, TextRole};

use super::{Category, Rows};
use crate::lettering::Typing;
use crate::tools::SubTool;

/// Clip Studio Paint's Text tool property: the font, its size,
/// the direction and the justification, also for the words
/// being typed. Returns the command a button asks for.
pub(super) fn text_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    sub: &mut SubTool,
    typing: Option<&mut Typing>,
    theme: &Theme,
) -> Option<&'static str> {
    rows.row(ui, "font", Category::Text, |ui, theme, enabled| {
        ui.add_enabled_ui(enabled, |ui| font_row(ui, sub, theme));
    });
    rows.slider(
        ui,
        "text-size",
        Category::Text,
        &tr!("size-2"),
        &mut sub.tip.size,
        6.0..=400.0,
        &tr!("px"),
        true,
    );
    // Bold, italic, underline and strike through: each a switch.
    rows.row(ui, "text-style", Category::Text, |ui, theme, enabled| {
        style_row(ui, &mut sub.text_style, theme, enabled);
    });
    rows.choice_u8(
        ui,
        "text-direction",
        Category::Text,
        &tr!("direction"),
        &mut sub.kind,
        &[tr!("pref-horizontal"), tr!("pref-vertical")],
    );
    rows.check(
        ui,
        "text-centered",
        Category::Text,
        &tr!("centered"),
        None,
        &mut sub.whole,
    );
    // Clip Studio Paint's letter spacing, line spacing and justification.
    rows.slider(
        ui,
        "letter-spacing",
        Category::Text,
        &tr!("letter-spacing"),
        &mut sub.tracking,
        -0.3..=1.5,
        &tr!("em"),
        false,
    );
    let mut leading = if sub.leading > 0.0 { sub.leading } else { 1.0 };
    if rows.slider(
        ui,
        "line-spacing",
        Category::Text,
        &tr!("line-spacing"),
        &mut leading,
        0.5..=3.0,
        "x",
        false,
    ) {
        sub.leading = leading;
    }
    rows.choice_u8(
        ui,
        "justify",
        Category::Text,
        &tr!("justify"),
        &mut sub.justify,
        &[
            tr!("justify-start"),
            tr!("justify-middle"),
            tr!("justify-end"),
        ],
    );
    // Ruby (furigana): a reading over the selected words.
    if let Some(typing) = typing {
        rows.row(ui, "ruby", Category::Text, |ui, _, _| {
            ruby_rows(ui, typing, theme)
        });
    }
    // Fit Text to Balloon and its two settings.
    let fit = rows.button(ui, "fit-text", Category::Text, &tr!("fit-text-to-balloon"));
    rows.slider(
        ui,
        "fit-margin",
        Category::Text,
        &tr!("fit-text-margin"),
        &mut sub.text_fit[0],
        0.0..=2.0,
        &tr!("em"),
        false,
    );
    rows.slider(
        ui,
        "fit-smallest",
        Category::Text,
        &tr!("fit-text-smallest"),
        &mut sub.text_fit[1],
        6.0..=200.0,
        &tr!("px"),
        true,
    );
    fit.then_some("story.fit_text")
}

/// The Style row: four switches, lit while on.
fn style_row(ui: &mut Ui, bits: &mut u8, theme: &Theme, enabled: bool) {
    use crate::tools::{STYLE_BOLD, STYLE_ITALIC, STYLE_STRIKE, STYLE_UNDERLINE};
    use sue_wm::icons::Icon;
    ui.horizontal(|ui| {
        super::name_cell(ui, &tr!("text-style"), theme);
        let side = sue_wm::ui::Density::of(ui).icon_button();
        for (bit, icon, name) in [
            (STYLE_BOLD, Icon::Bold, tr!("bold")),
            (STYLE_ITALIC, Icon::Italic, tr!("italic")),
            (STYLE_UNDERLINE, Icon::Underline, tr!("underline")),
            (STYLE_STRIKE, Icon::Strikethrough, tr!("strike-through")),
        ] {
            let on = *bits & bit != 0;
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
            let clicked = sue_wm::ui::icon_button(("sue-paint-text-style", bit), icon, &name)
                .selected(on)
                .enabled(enabled)
                .show_at(ui, rect, theme)
                .clicked();
            if clicked {
                *bits ^= bit;
            }
        }
    });
}

/// The font: Sue's own, or any installed family from Sue's font list,
/// in a popover under the box.
fn font_row(ui: &mut Ui, sub: &mut SubTool, theme: &Theme) {
    // Row labels carry no colon.
    let label = crate::dialogs::bare(tr!("font"));
    let row = super::grid_row(ui, theme, &label);
    let shown = if sub.font.is_empty() {
        tr!("default-font-inter")
    } else {
        sub.font.clone()
    };
    let open_id = egui::Id::unique("sue-paint-text-tool-font-open");
    let mut open = ui.data(|data| data.get_temp::<bool>(open_id).unwrap_or(false));
    let field = row.field();
    let response = ui
        .scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
            sue_wm::ui::picker_box(
                ui,
                "sue-paint-text-tool-font",
                &shown,
                &label,
                open,
                field.width(),
                theme,
            )
        })
        .inner;
    if response.clicked() {
        open = !open;
    }
    sue_wm::ui::popover(
        ui.ctx(),
        egui::Id::unique("sue-paint-text-tool-font-list"),
        field,
        &mut open,
        theme,
        |ui| {
            ui.set_width(field.width().max(theme.space(Space::P48) * 4.0));
            egui::ScrollArea::vertical()
                .max_height(theme.line_height(TextRole::Body) * 16.0)
                .show(ui, |ui| {
                    if sue_wm::ui::list_row(
                        "sue-paint-text-font-default",
                        &tr!("default-font-inter"),
                    )
                    .selected(sub.font.is_empty())
                    .show(ui, theme)
                    .response
                    .clicked()
                    {
                        sub.font = String::new();
                    }
                    let selected = sub.font.clone();
                    if let Some(family) = sue_wm::fonts::list_ui(ui, &selected, "") {
                        sub.font = family;
                    }
                });
        },
    );
    ui.data_mut(|data| data.insert_temp(open_id, open));
}

/// The reading of the words picked, and the buttons that set and remove
/// it.
fn ruby_rows(ui: &mut Ui, typing: &mut Typing, theme: &Theme) {
    let label = tr!("ruby");
    let field = sue_wm::ui::input::text_field("sue-paint-ruby", &mut typing.reading)
        .label(&label)
        .hint(&tr!("ruby-hint"))
        .show(ui, theme);
    if field.gained_focus() || field.clicked() {
        typing.reading_focus = true;
    }
    if field.lost_focus() {
        if ui.input(|input| input.key_pressed(egui::Key::Enter)) && !typing.selected.is_empty() {
            typing.add_ruby();
        }
        typing.reading_focus = false;
    }
    ui.horizontal(|ui| {
        let chosen = !typing.selected.is_empty();
        let set = tr!("set-ruby");
        let can_set = chosen && !typing.reading.trim().is_empty();
        let response = sue_wm::ui::button("sue-paint-set-ruby", &set)
            .enabled(can_set)
            .show(ui, theme);
        let response = if can_set {
            response
        } else {
            response.on_hover_text(tr!("ruby-needs-selection"))
        };
        if response.clicked() {
            typing.add_ruby();
        }
        let remove = tr!("remove-ruby");
        if sue_wm::ui::button("sue-paint-remove-ruby", &remove)
            .enabled(chosen && typing.has_ruby())
            .show(ui, theme)
            .clicked()
        {
            typing.remove_ruby();
        }
    });
}
