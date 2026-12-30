//! Tool Property for the Text tool.

use egui::Ui;
use sue_wm::Theme;
use sue_wm::ui::Space;

use super::{Category, Rows};
use crate::lettering::Typing;
use crate::tools::SubTool;

/// The signs of comic lettering a keyboard has no key for: hearts, stars,
/// notes, the marks of a shout, a wavy line, quotes, rings and arrows.
const SIGNS: [char; 24] = [
    '\u{2665}', '\u{2661}', '\u{2605}', '\u{2606}', '\u{266a}', '\u{266b}', '\u{203c}', '\u{2049}',
    '\u{ff01}', '\u{ff1f}', '\u{2026}', '\u{301c}', '\u{203b}', '\u{25cb}', '\u{25cf}', '\u{25ce}',
    '\u{300c}', '\u{300d}', '\u{300e}', '\u{300f}', '\u{2190}', '\u{2191}', '\u{2192}', '\u{2193}',
];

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
        &crate::dialogs::bare(tr!("justify")),
        &mut sub.justify,
        &[
            tr!("justify-start"),
            tr!("justify-middle"),
            tr!("justify-end"),
        ],
    );
    if let Some(typing) = typing {
        rows.row(ui, "signs", Category::Text, |ui, _, _| {
            signs_rows(ui, typing, sub, theme);
        });
        // Ruby (furigana): a reading over the selected words.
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
        sue_wm::fonts::shown(&sub.font)
    };
    let open_id = egui::Id::unique("sue-paint-text-tool-font-open");
    let mut open = ui.data(|data| data.get_temp::<bool>(open_id).unwrap_or(false));
    let mut picked = false;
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
            if let Some(family) =
                sue_wm::fonts::menu_ui(ui, &sub.font, &tr!("default-font-inter"), theme)
            {
                sub.font = family;
                picked = true;
            }
        },
    );
    ui.data_mut(|data| data.insert_temp(open_id, open && !picked));
}

/// Clip Studio Paint's Character palette: a click types a sign. Those of
/// comic lettering show, and all of the font's open in a list.
fn signs_rows(ui: &mut Ui, typing: &mut Typing, sub: &SubTool, theme: &Theme) {
    super::name_cell(ui, &tr!("text-signs"), theme);
    let side = sue_wm::ui::Density::of(ui).icon_button();
    let gap = theme.space(Space::P2);
    let across = ((ui.available_width() + gap) / (side + gap))
        .floor()
        .max(1.0) as usize;
    let down = SIGNS.len().div_ceil(across) as f32;
    let size = egui::vec2(ui.available_width(), down * (side + gap) - gap);
    let (area, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    for (index, sign) in SIGNS.into_iter().enumerate() {
        let at = egui::vec2((index % across) as f32, (index / across) as f32) * (side + gap);
        let rect = egui::Rect::from_min_size(area.min + at, egui::Vec2::splat(side));
        let sign = sign.to_string();
        let salt = ("sue-paint-text-sign", &sign);
        if sue_wm::ui::button(salt, &sign)
            .show_at(ui, rect, theme)
            .clicked()
        {
            typing.insert(&sign);
        }
    }
    let label = sue_lang::tr!("wm", "font-characters");
    let mut open = typing.characters.is_some();
    let width = ui.available_width();
    let field = sue_wm::ui::picker_box(
        ui,
        "sue-paint-text-characters",
        &label,
        &label,
        open,
        width,
        theme,
    );
    if field.clicked() {
        open = !open;
        typing.characters = open.then(Default::default);
    }
    let Some(list) = typing.characters.as_mut() else {
        return;
    };
    let style = crate::lettering::text_style(sub.text_style);
    let picked = sue_wm::ui::popover(
        ui.ctx(),
        egui::Id::unique("sue-paint-text-characters-list"),
        field.rect,
        &mut open,
        theme,
        |ui| {
            ui.set_width(width.max(theme.space(Space::P48) * 6.0));
            sue_wm::fonts::characters_ui(ui, &sub.font, style.bold, style.italic, list, theme)
        },
    )
    .flatten();
    if let Some(sign) = picked {
        typing.insert(&sign.to_string());
    }
    if !open {
        typing.characters = None;
        // The words being typed do not end with the list.
        ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    }
}

/// The reading of the words picked, and the buttons that set and remove
/// it.
fn ruby_rows(ui: &mut Ui, typing: &mut Typing, theme: &Theme) {
    let label = tr!("ruby");
    let field = sue_wm::ui::input::text_field("sue-paint-ruby", &mut typing.reading)
        .label(&label)
        .hint(&tr!("ruby-hint"))
        .show(ui, theme);
    if field.lost_focus()
        && ui.input(|input| input.key_pressed(egui::Key::Enter))
        && !typing.selected.is_empty()
    {
        typing.add_ruby();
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
