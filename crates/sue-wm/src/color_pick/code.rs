//! Direct color entry for a compact picker. Text is a draft until
//! Enter or focus loss. Escape leaves the incoming color alone.

use egui::{Id, Rect, Stroke, StrokeKind, Ui};

use crate::Theme;
use crate::ui::{Radius, Tip, text_field, tooltip};

/// Reads three or six hex digits, a comma-separated RGB triplet or
/// an `rgb()` color with byte components. No alpha is silently dropped.
#[must_use]
pub fn parse_rgb_code(text: &str) -> Option<[u8; 3]> {
    parse(text, None).map(|[r, g, b, _]| [r, g, b])
}

fn parse(text: &str, alpha: Option<u8>) -> Option<[u8; 4]> {
    let text = text.trim();
    if !text.is_ascii() {
        return None;
    }
    let functional = text
        .get(..4)
        .is_some_and(|s| s.eq_ignore_ascii_case("rgb("));
    let a = alpha.unwrap_or(255);
    if functional || text.contains(',') {
        let values = if functional {
            text[4..].strip_suffix(')')?
        } else {
            text
        };
        let value = |token: &str| {
            let n = token.trim();
            if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            n.parse::<u8>().ok()
        };
        let comma = values.contains(',');
        let mut parts = values.split(',');
        let mut words = values.split_ascii_whitespace();
        let mut next = || if comma { parts.next() } else { words.next() };
        let rgb = [value(next()?)?, value(next()?)?, value(next()?)?, a];
        return next().is_none().then_some(rgb);
    }
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let (step, with_alpha) = match digits.len() {
        3 => (1, false),
        6 => (2, false),
        4 if alpha.is_some() => (1, true),
        8 if alpha.is_some() => (2, true),
        _ => return None,
    };
    let channel = |i: usize| {
        let n = u8::from_str_radix(&digits[i * step..(i + 1) * step], 16).ok()?;
        Some(if step == 1 { n * 17 } else { n })
    };
    Some([
        channel(0)?,
        channel(1)?,
        channel(2)?,
        if with_alpha { channel(3)? } else { a },
    ])
}

#[derive(Clone, Default)]
struct Draft {
    before: [u8; 4],
    text: String,
    changed: bool,
}

/// A compact field at `rect`. RGB codes keep the existing alpha.
/// An alpha-enabled field also accepts four or eight hex digits.
pub fn color_code(
    ui: &mut Ui,
    id: Id,
    rect: Rect,
    rgba: [u8; 4],
    alpha: bool,
    label: &str,
    theme: &Theme,
) -> Option<[u8; 4]> {
    if !rect.is_positive() {
        return None;
    }
    let key = id.with(("color-code-draft", alpha));
    let [r, g, b, a] = rgba;
    // Reuse the text buffer and the cache slot through idle frames.
    let mut draft =
        ui.data_mut(|store| std::mem::take(store.get_temp_mut_or_default::<Draft>(key)));
    if draft.before != rgba || (draft.text.is_empty() && !draft.changed) {
        draft = Draft {
            before: rgba,
            text: if alpha {
                format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
            } else {
                format!("#{r:02x}{g:02x}{b:02x}")
            },
            changed: false,
        };
    }
    let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let response = text_field(("color-code", id), &mut draft.text)
        .label(label)
        .show_at(ui, rect, theme);
    draft.changed |= response.changed();
    let parsed = if draft.changed {
        parse(&draft.text, alpha.then_some(a))
    } else {
        None
    };
    let invalid = draft.changed && parsed.is_none();
    if invalid {
        ui.painter().rect_stroke(
            rect,
            theme.radius(Radius::Xs),
            Stroke::new(1., theme.warning()),
            StrokeKind::Inside,
        );
    }
    let help = if alpha {
        tr!("color-code-opacity-help")
    } else {
        tr!("color-code-help")
    };
    let response = tooltip(response, &Tip::new(label).help(&help), theme);
    if response.lost_focus() {
        if !cancel {
            return parsed;
        }
    } else if response.has_focus() || !draft.changed {
        ui.data_mut(|store| *store.get_temp_mut_or_default::<Draft>(key) = draft);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_entries_preserve_alpha_and_accept_only_complete_colors() {
        for input in [
            "#3aF",
            "  33AAff ",
            "rgb(51,170, 255)",
            "RGB(51 170 255)",
            "51, 170, 255",
        ] {
            assert_eq!(parse_rgb_code(input), Some([51, 170, 255]));
            assert_eq!(parse(input, Some(73)), Some([51, 170, 255, 73]));
        }
        for input in ["#3af8", "33aaff88"] {
            assert_eq!(parse(input, Some(42)), Some([51, 170, 255, 136]));
            assert!(parse_rgb_code(input).is_none());
        }
        for input in [
            "",
            "##112233",
            "#g12",
            "0,0,256",
            "1,2,",
            "rgb(30 0)",
            "rgb(0,,2)",
            "-1,0,1",
            "1122",
            "rgb(0,1,2,3)",
            "AAア",
        ] {
            assert_eq!(parse_rgb_code(input), None, "{input}");
        }
    }
}
