//! Character formatting on a raster text layer. The layer's settings
//! are the defaults. Only exceptions need a TextMarks component.

use std::ops::Range;

use sue_model::{CharFormat, Mark, char_format, mark_kind, marks_by_paragraph};

use super::Lettering;

impl Lettering {
    pub(crate) fn has_ranges(&self) -> bool {
        !self.ruby.is_empty() || !self.marks.marks().is_empty() || self.fit.is_some()
    }

    /// Move all mark boundaries in one pass, even for Replace All.
    /// Insertions inherit the preceding character. Replacements take
    /// the style of the first character replaced, so replacing a whole
    /// emphasized word retains its emphasis. Offsets here are bytes.
    pub(super) fn move_marks(&mut self, starts: &[usize], removed: usize, inserted: usize) {
        let shift = |at: usize| {
            // At a caret both meeting edges advance together. At byte
            // zero keep the first span anchored so it accepts a prefix.
            let count = if removed == 0 && at != 0 {
                starts.partition_point(|&start| start <= at)
            } else {
                starts.partition_point(|&start| start < at)
            };
            if count == 0 {
                return at;
            }
            let end = starts[count - 1] + removed;
            (at.max(end) - count * removed).saturating_add(count.saturating_mul(inserted))
        };
        let marks = self
            .marks
            .marks()
            .iter()
            .filter_map(|mark| {
                let range = shift(mark.range.start)..shift(mark.range.end);
                (!range.is_empty()).then(|| Mark {
                    range,
                    ..mark.clone()
                })
            })
            .collect();
        self.marks.restore(marks);
    }

    /// The same resolved byte ranges feed the rasterizer and export.
    /// Group marks by the intervals between their edges so a long page
    /// of alternating emphasis does not scan every mark for each word.
    pub(crate) fn runs(&self) -> Vec<(Range<usize>, CharFormat)> {
        let marks = self.marks.marks();
        if marks.is_empty() {
            return Vec::new();
        }
        let whole = 0..self.content.len();
        let bold = Mark::new(whole.clone(), mark_kind::BOLD, self.style.bold);
        let italic = Mark::new(whole.clone(), mark_kind::ITALIC, self.style.italic);
        let under = Mark::new(whole.clone(), mark_kind::UNDERLINE, self.style.underline);
        let strike = Mark::new(whole.clone(), mark_kind::STRIKE, self.style.strike);
        let mut cuts = vec![0, whole.end];
        for mark in marks {
            for at in [mark.range.start, mark.range.end] {
                if self.content.is_char_boundary(at) {
                    cuts.push(at);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let pieces: Vec<_> = cuts.windows(2).map(|pair| pair[0]..pair[1]).collect();
        let active = marks_by_paragraph(marks, &pieces);
        let mut out: Vec<(Range<usize>, CharFormat)> = Vec::new();
        for (piece, mut group) in pieces.into_iter().zip(active) {
            group.splice(0..0, [&bold, &italic, &under, &strike]);
            let style = char_format(&group, &piece);
            if let Some((last, known)) = out.last_mut()
                && *known == style
            {
                last.end = piece.end;
            } else {
                out.push((piece, style));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_at_inline_edges_inherits_the_left_style_or_first_at_zero() {
        let mut text = Lettering::new([0.; 2], [0; 3]);
        text.content = "go now".to_owned();
        text.marks.add(Mark::new(0..3, mark_kind::BOLD, true));
        text.marks.add(Mark::new(3..6, mark_kind::ITALIC, true));
        for (at, words) in [(3, "fast "), (11, "!"), (0, "é ")] {
            let before = text.content.clone();
            text.content.insert_str(at, words);
            text.follow_edit(&before);
        }
        let styles = text
            .runs()
            .into_iter()
            .map(|(range, style)| (&text.content[range], style.bold, style.italic))
            .collect::<Vec<_>>();
        assert_eq!(styles, [("é go fast ", true, false), ("now!", false, true)]);
    }
}
