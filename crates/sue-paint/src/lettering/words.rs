//! Words of a text layer lettered apart from the rest, as Clip Studio
//! Paint's Text tool does it: pick them on the canvas and the font, the
//! size, the color and the style in Tool Property are theirs.

use std::ops::Range;

use egui::Pos2;
use sue_core::{Color, Value};
use sue_model::mark_kind;
use sue_type::raster::{CaretSlot, TextStyle};

use super::{Lettering, Look, Typing};
use crate::tools::{STYLE_BOLD, STYLE_ITALIC, STYLE_UNDERLINE, SubTool};

/// The keys that style the picked words, as every text editor has them.
pub(super) const STYLE_KEYS: [(egui::Key, u8); 3] = [
    (egui::Key::B, STYLE_BOLD),
    (egui::Key::I, STYLE_ITALIC),
    (egui::Key::U, STYLE_UNDERLINE),
];

impl Lettering {
    /// The bytes of the characters `chars`.
    fn bytes_of(&self, chars: &Range<usize>) -> Range<usize> {
        let at = |index| {
            let mut starts = self.content.char_indices();
            starts.nth(index).map_or(self.content.len(), |(at, _)| at)
        };
        at(chars.start)..at(chars.end)
    }

    /// How the characters `chars` are lettered: as the first of them is, or
    /// the layer when there are none.
    pub(super) fn look_of(&self, chars: &Range<usize>) -> Look {
        let mut look = Look::of(self);
        let start = self.bytes_of(chars).start;
        let runs = if chars.is_empty() {
            Vec::new()
        } else {
            self.runs()
        };
        if let Some((_, run)) = runs.into_iter().find(|(range, _)| range.contains(&start)) {
            look.style = TextStyle {
                bold: run.bold,
                italic: run.italic,
                underline: run.underline,
                strike: run.strike,
            };
            look.font = run.font.unwrap_or(look.font);
            look.size *= run.scale.unwrap_or(1.0);
            look.rgb = run.color.unwrap_or(look.rgb);
        }
        look
    }

    /// Takes what changed from `before` to `now`: the font, size, color and
    /// style for the characters `chars`, the direction and the spacing for
    /// the layer. With none picked, or all, it is the layer that changes;
    /// words lettered apart keep what is their own unless they are picked.
    pub(super) fn restyle(&mut self, chars: &Range<usize>, before: &Look, now: &Look) {
        let bytes = self.bytes_of(chars);
        let all = 0..self.content.len();
        let whole = bytes.is_empty() || bytes == all;
        let picked = !bytes.is_empty();
        let mut change = |kind: &str, own: Option<Value>| {
            if picked {
                self.marks.set(bytes.clone(), kind, own);
            }
        };
        if before.font != now.font {
            let own = (!whole && now.font != self.font).then(|| Value::from(now.font.clone()));
            change(mark_kind::FONT, own);
            if whole {
                self.font.clone_from(&now.font);
            }
        }
        if before.size.to_bits() != now.size.to_bits() {
            let scale = f64::from(now.size / self.size.max(0.01));
            let own = (!whole && (scale - 1.0).abs() > 1e-3).then(|| Value::from(scale));
            change(mark_kind::SCALE, own);
            if whole {
                self.size = now.size;
            }
        }
        if before.rgb != now.rgb {
            let [r, g, b] = now.rgb;
            let own = (!whole && now.rgb != self.rgb).then(|| Value::Color(Color::srgb8(r, g, b)));
            change(mark_kind::COLOR, own);
            if whole {
                self.rgb = now.rgb;
            }
        }
        for (kind, was, on, layer) in [
            (
                mark_kind::BOLD,
                before.style.bold,
                now.style.bold,
                &mut self.style.bold,
            ),
            (
                mark_kind::ITALIC,
                before.style.italic,
                now.style.italic,
                &mut self.style.italic,
            ),
            (
                mark_kind::UNDERLINE,
                before.style.underline,
                now.style.underline,
                &mut self.style.underline,
            ),
            (
                mark_kind::STRIKE,
                before.style.strike,
                now.style.strike,
                &mut self.style.strike,
            ),
        ] {
            if was != on {
                change(kind, (!whole && on != *layer).then(|| Value::from(on)));
                if whole {
                    *layer = on;
                }
            }
        }
        self.vertical = now.vertical;
        self.center = now.center;
        self.tracking = now.tracking;
        self.leading = now.leading;
        self.justify = now.justify;
    }
}

impl Typing {
    /// The Text tool's settings became `look`: the words picked take it.
    pub(super) fn restyle(&mut self, look: Look) {
        self.lettering
            .restyle(&self.selected, &self.settings, &look);
        self.settings = look;
    }

    /// Shows the font, size and style of the words picked in the Text tool
    /// when others are picked than before.
    pub(super) fn show_look(&mut self, sub: &mut SubTool) {
        if self.shown == self.selected {
            return;
        }
        self.shown = self.selected.clone();
        let look = self.lettering.look_of(&self.selected);
        sub.font.clone_from(&look.font);
        sub.tip.size = look.size;
        sub.text_style = super::style_bits(look.style);
        self.settings.font = look.font;
        self.settings.size = look.size;
        self.settings.style = look.style;
    }

    /// Puts the caret at `p` (picture pixels); with `extend` the letters
    /// from where it stood are picked.
    pub(crate) fn pick(&mut self, p: Pos2, extend: bool) {
        let index = self.index_at(p);
        if !extend {
            self.anchor = index;
        }
        self.place = Some((index, self.anchor));
    }

    /// Types `sign` where the caret is, over what is picked.
    pub(crate) fn insert(&mut self, sign: &str) {
        let before = self.lettering.content.clone();
        let over = self.lettering.bytes_of(&self.selected);
        self.lettering.content.replace_range(over, sign);
        self.lettering.follow_edit(&before);
        let end = self.selected.start + sign.chars().count();
        self.anchor = end;
        self.selected = end..end;
        self.place = Some((end, end));
    }

    /// Picks the word around the character `index`, or with `line` its
    /// whole line.
    pub(super) fn pick_around(&mut self, index: usize, line: bool) {
        let text = &self.lettering.content;
        let at = self.lettering.bytes_of(&(index..index)).start;
        let (start, end) = if line {
            let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
            let end = text[at..].find('\n').map_or(text.len(), |end| at + end);
            (start, end)
        } else {
            sue_type::editor::word_around(text, at)
        };
        let count = |to: usize| text[..to].chars().count();
        self.anchor = count(start);
        self.place = Some((count(end), self.anchor));
    }

    /// The letters picked, each as a quadrilateral on the picture, from the
    /// caret places `slots`.
    pub(super) fn picked(&self, slots: &[CaretSlot]) -> Vec<[[f32; 2]; 4]> {
        self.lettering
            .content
            .chars()
            .enumerate()
            .skip(self.selected.start)
            .take(self.selected.len())
            .filter(|(_, ch)| *ch != '\n')
            .filter_map(|(index, _)| {
                let (a, b) = (slots.get(index)?, slots.get(index + 1)?);
                Some([a.top, b.top, b.bottom, a.bottom])
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(content: &str) -> Lettering {
        let mut text = Lettering::new([10.0, 10.0], [0, 0, 0]);
        text.content = content.to_owned();
        text.size = 40.0;
        text
    }

    #[test]
    fn picked_words_take_a_look_of_their_own() {
        let mut text = words("é big day");
        let picked = 2..5;
        let before = text.look_of(&picked);
        let mut now = before.clone();
        now.size = 80.0;
        now.font = "Hack".to_owned();
        now.rgb = [200, 0, 0];
        now.style.bold = true;
        text.restyle(&picked, &before, &now);
        // The layer keeps its own; only "big" is lettered apart.
        assert_eq!((text.size, text.font.as_str()), (40.0, ""));
        assert_eq!(text.look_of(&(0..1)), before);
        assert_eq!(text.look_of(&(6..9)), before);
        assert_eq!(text.look_of(&picked), now);
        // The layer's size takes them along.
        let layer = text.look_of(&(0..0));
        let mut half = layer.clone();
        half.size = 20.0;
        text.restyle(&(0..0), &layer, &half);
        assert_eq!(text.look_of(&picked).size, 40.0);
        // Back to the layer's look leaves nothing behind.
        text.restyle(&picked, &text.look_of(&picked), &half);
        assert!(text.marks.marks().is_empty(), "{:?}", text.marks);
    }

    #[test]
    fn a_look_for_all_the_words_is_the_layers() {
        let mut text = words("one two");
        let before = text.look_of(&(0..3));
        let mut now = before.clone();
        now.style.italic = true;
        text.restyle(&(0..3), &before, &now);
        assert!(!text.marks.marks().is_empty());
        let mut all = now.clone();
        all.style.italic = false;
        text.restyle(&(0..7), &now, &all);
        assert!(text.marks.marks().is_empty() && !text.style.italic);
        // With nothing picked, a word of its own stays as it is.
        text.restyle(&(0..3), &all, &now);
        let mut big = all.clone();
        big.size = 60.0;
        big.leading = 2.0;
        text.restyle(&(4..4), &all, &big);
        assert_eq!((text.size, text.leading), (60.0, 2.0));
        assert!(text.look_of(&(0..3)).style.italic);
    }
}
