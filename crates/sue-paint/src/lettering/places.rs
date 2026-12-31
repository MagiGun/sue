//! Where the words of a page stand, line by line and in reading order, for
//! files that say them beside showing them: a PDF's text to search and
//! copy, what an e-book reads aloud.

use sue_core::{Arena, EntityId};
use sue_model::picture::LayerStyle;
use sue_type::raster::caret_slots_runs;

use super::{Lettering, area_of};

/// A line of lettering on the picture, in its pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub text: String,
    /// Where its foot begins; a column's is its left side.
    pub from: [f32; 2],
    /// Where its foot ends.
    pub to: [f32; 2],
    /// How high it is.
    pub size: f32,
}

impl Lettering {
    /// Its lines as they are drawn, without the empty ones. Words along a
    /// curve are one level line as long as the curve is wide.
    fn lines(&self) -> Vec<Line> {
        let slots = caret_slots_runs(&self.spec(), &self.runs());
        let mut out = Vec::new();
        let mut at = 0;
        for text in self.content.split('\n') {
            let end = at + text.chars().count();
            let own = slots.get(at..=end).unwrap_or_default();
            at = end + 1;
            let (Some(first), Some(last)) = (own.first(), own.last()) else {
                continue;
            };
            if text.trim().is_empty() {
                continue;
            }
            let size = (first.top[0] - first.bottom[0]).hypot(first.top[1] - first.bottom[1]);
            let (mut from, mut to) = (first.bottom, last.bottom);
            if !self.path.is_empty() {
                let across = |pick: fn(f32, f32) -> f32, start| {
                    own.iter().map(|slot| slot.bottom[0]).fold(start, pick)
                };
                let low = own
                    .iter()
                    .map(|slot| slot.bottom[1])
                    .fold(f32::MIN, f32::max);
                from = [across(f32::min, f32::MAX), low];
                to = [across(f32::max, f32::MIN), low];
            }
            out.push(Line {
                text: text.to_owned(),
                from,
                to,
                size,
            });
        }
        out
    }
}

/// One text of a page, with the area it is read by.
struct Text {
    area: [f32; 4],
    lines: Vec<Line>,
}

/// The lettering that shows on `page` without its drafts, a list of lines
/// for each text, in reading order: row by row, and in a book bound on the
/// right from right to left. Two pages combined are read one after the
/// other.
pub(crate) fn of_page(arena: &Arena, page: EntityId, right_to_left: bool) -> Vec<Vec<Line>> {
    let shown = |style: &LayerStyle| style.visible && !style.draft && style.opacity > 0.0;
    let texts = crate::doc::layers(arena, page)
        .into_iter()
        .filter(|info| shown(&info.style))
        .filter(|info| {
            let mut around = crate::doc::folders_around(arena, info.id).into_iter();
            around.all(|id| arena.get_by_id(id).is_ok_and(|e| shown(&LayerStyle::of(e))))
        })
        .filter_map(|info| {
            let entity = arena.get_by_id(info.id).ok()?;
            let by = info.style.offset.map(|value| value as f32);
            let mut lines = Lettering::of(entity)?.lines();
            for line in &mut lines {
                for point in [&mut line.from, &mut line.to] {
                    *point = [point[0] + by[0], point[1] + by[1]];
                }
            }
            let [x0, y0, x1, y1] = area_of(entity)?;
            let area = [x0 + by[0], y0 + by[1], x1 + by[0], y1 + by[1]];
            (!lines.is_empty()).then_some(Text { area, lines })
        })
        .collect();
    let half = arena
        .get_by_id(page)
        .ok()
        .and_then(sue_model::picture::size)
        .filter(|_| crate::story::is_spread(arena, page))
        .map(|[width, _]| width as f32 / 2.0);
    in_reading_order(texts, right_to_left, half)
        .into_iter()
        .map(|text| text.lines)
        .collect()
}

/// `texts` as they are read, the pages on both sides of `half` apart.
fn in_reading_order(texts: Vec<Text>, right_to_left: bool, half: Option<f32>) -> Vec<Text> {
    let middle = |a: f32, b: f32| f32::midpoint(a, b);
    let later = |text: &Text| {
        half.is_some_and(|half| (middle(text.area[0], text.area[2]) < half) == right_to_left)
    };
    let (second, first): (Vec<_>, Vec<_>) = texts.into_iter().partition(later);
    let mut out = Vec::new();
    for mut rest in [first, second] {
        rest.sort_by(|a, b| a.area[1].total_cmp(&b.area[1]));
        while !rest.is_empty() {
            // What stands beside the topmost one is read with it.
            let top = rest.remove(0);
            let low = top.area[3];
            let (mut row, below): (Vec<_>, Vec<_>) = rest
                .into_iter()
                .partition(|text| middle(text.area[1], text.area[3]) <= low);
            row.push(top);
            row.sort_by(|a, b| {
                let [a, b] = [a, b].map(|text| middle(text.area[0], text.area[2]));
                if right_to_left {
                    b.total_cmp(&a)
                } else {
                    a.total_cmp(&b)
                }
            });
            out.extend(row);
            rest = below;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_stand_where_the_words_are_drawn() {
        let mut text = Lettering::new([10.0, 10.0], [0, 0, 0]);
        text.size = 40.0;
        text.content = "Wait!\n\nCome back".to_owned();
        let lines = text.lines();
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["Wait!", "Come back"]
        );
        let [first, last] = [&lines[0], &lines[1]];
        assert!(first.size > 30.0 && first.size < 80.0, "{first:?}");
        assert!(first.from[1] == first.to[1] && first.to[0] > first.from[0] + 40.0);
        // The empty line between them has its room.
        assert!(last.from[1] > first.from[1] + first.size * 1.5, "{last:?}");
        assert!(last.to[0] > first.to[0]);

        text.vertical = true;
        let lines = text.lines();
        let [first, last] = [&lines[0], &lines[1]];
        assert!((first.from[0] - first.to[0]).abs() < 0.01 && first.to[1] > first.from[1] + 40.0);
        assert!(last.from[0] < first.from[0], "columns go to the left");
    }

    #[test]
    fn a_page_is_read_row_by_row_in_the_books_direction() {
        let text = |name: &str, x: f32, y: f32| Text {
            area: [x, y, x + 20.0, y + 30.0],
            lines: vec![Line {
                text: name.to_owned(),
                from: [x, y],
                to: [x, y],
                size: 1.0,
            }],
        };
        let read = |right, half| {
            // The two of the first row do not begin at the same height.
            let texts = vec![
                text("c", 10.0, 100.0),
                text("b", 70.0, 10.0),
                text("a", 10.0, 4.0),
                text("d", 70.0, 90.0),
            ];
            in_reading_order(texts, right, half)
                .iter()
                .map(|text| text.lines[0].text.clone())
                .collect::<String>()
        };
        assert_eq!(read(false, None), "abcd");
        assert_eq!(read(true, None), "badc");
        // Two pages combined: all of one, then all of the other.
        assert_eq!(read(false, Some(50.0)), "acbd");
        assert_eq!(read(true, Some(50.0)), "bdac");
    }
}
