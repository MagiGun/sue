//! Every character of a font, as a grid to look through and pick from:
//! the signs no keyboard has. The words of a comic, a caption and every
//! other text of Sue can offer the same list, so it lives with the fonts.
//!
//! A big font has more than twenty thousand of them. They are read from
//! the font once and only the rows on screen are drawn, so the list
//! scrolls as fast as a short one.

use std::sync::{Arc, Mutex, PoisonError};

use egui::{Align2, FontFamily, FontId, RichText, Sense, Ui};

use super::{face_bytes, resolve};
use crate::Theme;
use crate::ui::{self, Density, Radius, ScrollView, Space, TextRole, Tip};

/// How many rows show before the list scrolls.
const ROWS: f32 = 8.0;

/// How much of its cell a character fills.
const FILLS: f32 = 0.62;

/// What the list keeps while it is open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CharacterList {
    /// What is typed in its search field.
    pub query: String,
    /// The character found or picked last: marked, its code shown.
    pub marked: Option<char>,
    /// The list was drawn before, so the field takes the keys only once.
    shown: bool,
}

/// The glyph a symbol font (Wingdings, Webdings) has for `ch`. Such a
/// font lists its signs from U+F000 on in a table of its own and says
/// nothing about letters, so only those codes ask it.
#[must_use]
pub fn symbol_glyph(face: &ttf_parser::Face<'_>, ch: char) -> Option<ttf_parser::GlyphId> {
    let code = u32::from(ch);
    if !(0xF000..=0xF0FF).contains(&code) {
        return None;
    }
    symbols(face)?.glyph_index(code)
}

/// The table of a symbol font: Windows' platform, encoding 0.
fn symbols<'a>(face: &ttf_parser::Face<'a>) -> Option<ttf_parser::cmap::Subtable<'a>> {
    let tables = face.tables().cmap?.subtables;
    tables.into_iter().find(|table| {
        table.platform_id == ttf_parser::PlatformId::Windows && table.encoding_id == 0
    })
}

/// Whether `ch` can show in a list at all: no spaces, controls and marks
/// that only change how others are set.
fn shows(ch: char) -> bool {
    !ch.is_whitespace()
        && !ch.is_control()
        && !matches!(ch,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}'
            | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
            | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// The characters face `index` of the font file `bytes` draws, by code.
fn read(bytes: &[u8], index: u32) -> Vec<char> {
    let Ok(face) = ttf_parser::Face::parse(bytes, index) else {
        return Vec::new();
    };
    let mut codes = Vec::new();
    if let Some(cmap) = face.tables().cmap {
        for table in cmap.subtables {
            if table.is_unicode() {
                table.codepoints(|code| codes.push(code));
            }
        }
    }
    if codes.is_empty()
        && let Some(table) = symbols(&face)
    {
        table.codepoints(|code| codes.push(code));
    }
    codes.sort_unstable();
    codes.dedup();
    codes
        .into_iter()
        .filter_map(char::from_u32)
        .filter(|&ch| {
            // A code can stand for an empty glyph.
            shows(ch)
                && face
                    .glyph_index(ch)
                    .or_else(|| symbol_glyph(&face, ch))
                    .is_some_and(|glyph| face.glyph_bounding_box(glyph).is_some())
        })
        .collect()
}

/// The characters the family `name` draws with the face closest to `bold`
/// and `italic`, by code. The last font asked for is kept, so asking every
/// frame costs nothing.
#[must_use]
pub fn characters(name: &str, bold: bool, italic: bool) -> Arc<[char]> {
    type Kept = Option<(String, [bool; 2], Arc<[char]>)>;
    static LAST: Mutex<Kept> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((known, style, found)) = last.as_ref()
        && known == name
        && *style == [bold, italic]
    {
        return found.clone();
    }
    // A font not found yet (the scan is still running) is asked for again.
    let Some((bytes, index)) = face_bytes(name, bold, italic) else {
        return Arc::new([]);
    };
    let found: Arc<[char]> = read(&bytes, index).into();
    *last = Some((name.to_owned(), [bold, italic], found.clone()));
    found
}

/// The code of `text` as people write one: `U+2764`, `u2764`, `0x2764`,
/// `&#x2764;` or `2764`. A short one stands for the start of its block
/// (`U+27` for `U+2700`), so the list moves while the code is typed.
/// Then whether it can be nothing but a code, and whether it is whole.
fn code_of(text: &str) -> Option<(u32, bool, bool)> {
    let text = text.trim().trim_end_matches(';').to_ascii_lowercase();
    let (digits, sure) = ["u+", "\\u", "0x", "&#x"]
        .iter()
        .find_map(|sign| text.strip_prefix(sign))
        .map_or((text.as_str(), false), |digits| (digits, true));
    let digits = digits.trim_matches(['{', '}']);
    let (least, most) = if sure { (1, 6) } else { (4, 6) };
    if !(least..=most).contains(&digits.len()) || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    let code = u32::from_str_radix(digits, 16).ok()?;
    let short = 4_usize.saturating_sub(digits.len()) as u32;
    Some((code << (4 * short), sure, short == 0))
}

/// Where `query` leads in `all`, sorted by code: to the character with the
/// code typed (or the next one the font has, while a code is not whole
/// yet), else to the first character typed that is there.
fn find(all: &[char], query: &str) -> Option<usize> {
    let query = query.trim();
    let exact = |ch: char| all.binary_search(&ch).ok();
    let mut typed = query.chars();
    if let (Some(only), None) = (typed.next(), typed.next()) {
        return exact(only);
    }
    if let Some((code, sure, whole)) = code_of(query) {
        if let Some(at) = char::from_u32(code).and_then(exact) {
            return Some(at);
        }
        if sure {
            let next = all.partition_point(|&ch| u32::from(ch) < code);
            return (!whole && next < all.len()).then_some(next);
        }
    }
    query.chars().find_map(exact)
}

/// How a code is written: `U+2764`.
fn code(ch: char) -> String {
    format!("U+{:04X}", u32::from(ch))
}

/// Every character of the family `name` in a grid, with a search over it:
/// a character or its code typed there is moved to and marked. Answers the
/// one clicked, or found when Enter is pressed.
pub fn characters_ui(
    ui: &mut Ui,
    name: &str,
    bold: bool,
    italic: bool,
    list: &mut CharacterList,
    theme: &Theme,
) -> Option<char> {
    let all = characters(name, bold, italic);
    let hint = tr!("font-characters-search");
    // A field asks for its caret to be scrolled into sight. This list is
    // over a palette or a sheet, which must not scroll away under it.
    let field = egui::ScrollArea::neither()
        .show(ui, |ui| {
            ui::search_field("sue-font-characters-search", &mut list.query)
                .hint(&hint)
                .label(&hint)
                .width(ui.available_width())
                .show(ui, theme)
        })
        .inner;
    // On touch the keyboard waits for a tap on the field.
    if !list.shown && Density::of(ui) != Density::Touch {
        field.request_focus();
    }
    list.shown = true;
    let mut go = None;
    let looked = !list.query.trim().is_empty();
    if field.changed() {
        go = find(&all, &list.query);
        list.marked = go.map(|at| all[at]);
    }
    let mut picked = None;
    // The key is used up: it is not a new line in the words as well.
    let enter =
        |input: &mut egui::InputState| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
    if field.lost_focus() && ui.input_mut(enter) {
        picked = list.marked.filter(|_| looked);
    }
    // One line of what is found or picked, or how many there are.
    let status = match list.marked {
        Some(ch) => code(ch),
        None if looked => tr!("font-characters-missing"),
        None => tr!("font-characters-count", count = all.len()),
    };
    ui.label(
        RichText::new(status)
            .size(theme.text_size(TextRole::Caption))
            .color(theme.text_muted()),
    );
    let family = resolve(ui.ctx(), name, bold, italic).family;
    grid(ui, &all, family, go, &mut list.marked, theme).or(picked)
}

/// The characters `all` as a grid, drawn with `family`; the one at `go` is
/// scrolled to. Answers the one clicked, which is then the marked one.
fn grid(
    ui: &mut Ui,
    all: &[char],
    family: FontFamily,
    go: Option<usize>,
    mark: &mut Option<char>,
    theme: &Theme,
) -> Option<char> {
    let side = Density::of(ui).icon_button().max(theme.space(Space::P32));
    let font = FontId::new((side * FILLS).round(), family);
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let across = (ui.available_width() / side).floor().max(1.0) as usize;
        let cell = egui::vec2(ui.available_width() / across as f32, side);
        ScrollView::vertical("sue-font-characters")
            .max_height(side * ROWS)
            .auto_shrink(false, true)
            .on(theme.surface(3))
            .always_bars(true)
            .show_rows(ui, theme, side, all.len().div_ceil(across), |ui, rows| {
                let first = rows.start;
                let origin = ui.cursor().min;
                let place = |at: usize| {
                    let row = (at / across) as f32 - first as f32;
                    let min = origin + egui::vec2((at % across) as f32, row) * cell;
                    egui::Rect::from_min_size(min, cell)
                };
                if let Some(at) = go {
                    ui.scroll_to_rect_animation(
                        place(at),
                        Some(egui::Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                }
                let shown = (first * across).min(all.len())..(rows.end * across).min(all.len());
                let size = egui::vec2(ui.available_width(), rows.len() as f32 * side);
                ui.allocate_exact_size(size, Sense::hover());
                for at in shown {
                    let ch = all[at];
                    let rect = place(at);
                    let id = ui.scope_id().with(("sue-font-character", ch));
                    let response = ui.interact(rect, id, Sense::click());
                    let marked = *mark == Some(ch);
                    let corner = theme.corner(Radius::Sm);
                    let inside = rect.shrink(theme.space(Space::P2) * 0.5);
                    if response.hovered() || response.is_pointer_button_down_on() {
                        ui.painter().rect_filled(inside, corner, theme.hover);
                    }
                    if marked {
                        ui.painter().rect_stroke(
                            inside,
                            corner,
                            theme.selected_stroke(),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let sign = ch.to_string();
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        &sign,
                        font.clone(),
                        theme.text,
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, marked, &sign)
                    });
                    ui::focus_ring(ui, &response, theme.radius(Radius::Sm), theme);
                    if ui::tooltip(response, &Tip::new(&code(ch)), theme).clicked() {
                        picked = Some(ch);
                    }
                }
            });
    });
    *mark = picked.or(*mark);
    picked
}

#[cfg(test)]
mod tests {
    use super::super::{MONO, SANS};
    use super::*;
    use crate::ui::button::testkit::{Bench, key, node, nodes};

    #[test]
    fn a_font_lists_each_character_it_draws_once_and_in_order() {
        for name in [SANS, MONO, ""] {
            let all = characters(name, false, false);
            assert!(all.len() > 500, "{name}: {}", all.len());
            assert!(all.is_sorted_by(|a, b| a < b), "{name}");
            assert!(all.contains(&'A') && all.contains(&'\u{e9}'), "{name}");
            assert!(all.iter().all(|&ch| shows(ch)), "{name}");
        }
        assert!(characters("no family is called this", false, false).is_empty());
        // The faces of a family are lists of their own.
        assert!(!characters(SANS, true, false).is_empty());
    }

    #[test]
    fn a_character_is_found_by_itself_and_by_its_code() {
        let all: Vec<char> = "&27AZadeu\u{2665}\u{2708}\u{2764}\u{2765}\u{1f600}"
            .chars()
            .collect();
        assert!(all.is_sorted());
        let found = |query: &str| find(&all, query).map(|at| all[at]);
        assert_eq!(found("\u{2764}"), Some('\u{2764}'));
        for code in [
            "U+2764",
            "u+2764",
            "2764",
            " \\u2764",
            "\\u{2764}",
            "0x2764",
            "&#x2764;",
        ] {
            assert_eq!(found(code), Some('\u{2764}'), "{code}");
        }
        assert_eq!(found("U+1F600"), Some('\u{1f600}'));
        // The list moves along while the code is typed.
        assert_eq!(found("U+27"), Some('\u{2708}'));
        assert_eq!(found("0x276"), Some('\u{2764}'));
        // A whole code the font lacks is not some other character.
        assert_eq!(found("U+2766"), None);
        assert_eq!(found("U+"), None);
        assert_eq!(found("\u{2766}"), None);
        // Letters are letters unless they can only be a code.
        assert_eq!(found("Zed"), Some('Z'));
        assert_eq!(found("7"), Some('7'));
        assert_eq!(found(""), None);
        assert_eq!(code('\u{41}'), "U+0041");
        assert_eq!(code('\u{1f600}'), "U+1F600");
    }

    #[test]
    fn a_font_of_twenty_thousand_draws_only_the_rows_on_screen() {
        let all: Vec<char> = ('\u{4e00}'..).take(20_000).collect();
        let mut bench = Bench::new();
        let mut mark = None;
        let mut frame = |go: Option<usize>, events| {
            let (picked, output) = bench.frame(Density::Compact, events, |ui, theme| {
                ui.set_width(320.0);
                grid(ui, &all, FontFamily::Proportional, go, &mut mark, theme)
            });
            let mut shown: Vec<char> = nodes(&output)
                .iter()
                .filter_map(|(_, name, ..)| name.chars().next())
                .filter(|ch| all.contains(ch))
                .collect();
            shown.sort_unstable();
            (picked, shown)
        };
        let (_, top) = frame(None, Vec::new());
        assert_eq!(top[0], all[0]);
        assert!((60..=120).contains(&top.len()), "{}", top.len());
        // A character far down comes to the middle at once.
        frame(Some(15_000), Vec::new());
        frame(None, Vec::new());
        let (_, there) = frame(None, Vec::new());
        assert!(there.contains(&all[15_000]) && !there.contains(&all[0]));
        assert!(there.len() <= 120, "{}", there.len());
    }

    #[test]
    fn a_character_found_is_marked_and_enter_or_a_click_picks_it() {
        let mut bench = Bench::new();
        let mut list = CharacterList::default();
        let mut frame = |events| {
            bench.frame(Density::Compact, events, |ui, theme| {
                ui.set_width(320.0);
                characters_ui(ui, SANS, false, false, &mut list, theme)
            })
        };
        frame(Vec::new());
        // The search has the keys as the list opens.
        frame(vec![egui::Event::Text("U+2192".to_owned())]);
        frame(Vec::new());
        let (picked, output) = frame(Vec::new());
        assert_eq!(picked, None);
        let (role, _, on, _) = node(&output, "\u{2192}");
        assert_eq!(role, egui::accesskit::Role::Button);
        assert_eq!(on, Some(egui::accesskit::Toggled::True));
        let (picked, _) = frame(vec![key(egui::Key::Enter)]);
        assert_eq!(picked, Some('\u{2192}'));
        assert_eq!(list.marked, Some('\u{2192}'));
    }

    #[test]
    fn typing_in_its_search_never_scrolls_what_is_behind_it() {
        let mut bench = Bench::new();
        let mut list = CharacterList::default();
        // The sheet of a phone, its open list hanging below what it shows.
        let mut frame = |events| {
            let (top, _) = bench.frame(Density::Compact, events, |ui, theme| {
                let sheet = egui::ScrollArea::vertical().max_height(120.0);
                let sheet = sheet.show(ui, |ui| {
                    let (_, page) = ui.allocate_space(egui::vec2(320.0, 2000.0));
                    egui::Area::new(egui::Id::unique("over the sheet"))
                        .fixed_pos(egui::pos2(0.0, 300.0))
                        .show(ui.ctx(), |ui| {
                            ui.set_width(320.0);
                            characters_ui(ui, SANS, false, false, &mut list, theme)
                        });
                    page.top()
                });
                sheet.inner
            });
            top
        };
        let top = frame(Vec::new());
        frame(vec![egui::Event::Text("U+2192".to_owned())]);
        for _ in 0..30 {
            assert_eq!(frame(Vec::new()), top);
        }
        assert_eq!(list.marked, Some('\u{2192}'));
    }

    #[test]
    fn its_words_are_in_english() {
        for key in [
            "font-characters",
            "font-characters-search",
            "font-characters-count",
            "font-characters-missing",
        ] {
            assert!(sue_lang::has("wm", key), "{key}");
        }
    }
}
