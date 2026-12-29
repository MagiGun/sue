//! Use spare height for preset artwork and legible dimension lines.
//! Short screens and the desktop keep their existing compact rows.
use super::*;

pub(super) const TALL: f32 = 420.;

pub(super) struct Grid {
    pub columns: usize,
    pub rows: usize,
    pub cell: f32,
    pub height: f32,
    pub gap: f32,
}

pub(super) fn grid(bounds: Rect, minimum: f32, count: usize, mobile: bool) -> Grid {
    let width = bounds.width();
    let room = bounds.height();
    let roomy = mobile && room > 0.;
    // A pair of broad cards per row works on portrait tablets too.
    // Keep the wider grid where two columns would require scrolling.
    let paired =
        roomy && width <= 880. && room >= width * 0.78 && room >= count.div_ceil(2) as f32 * 110.;
    let target = if paired {
        minimum.max((width - 12.) * 0.5)
    } else {
        minimum
    };
    let (columns, rows, mut cell) = preset_grid(width, target, count);
    let mut gap = 10.;
    let height = if mobile {
        let base = if cell < 164. { 76. } else { 86. };
        if roomy {
            if room >= 480. && cell >= minimum + 4. {
                gap = 14.;
                cell = (width - gap * (columns - 1) as f32) / columns as f32;
            }
            let available = (room - (rows - 1) as f32 * gap) / rows as f32;
            // Retain comfortable minimums with a recent project or a
            // long translation. Very tall screens still leave breathing room.
            available
                .min((cell * 0.45 + 56.).min(158.))
                .floor()
                .max(base)
        } else {
            base
        }
    } else if width < 440. {
        56.
    } else {
        68.
    };
    Grid {
        columns,
        rows,
        cell,
        height,
        gap,
    }
}

/// The same type hierarchy works beside the return arrow and below a
/// preset glyph. Measure the active family and translation at the new
/// size. Only use the smaller role size where a line actually needs it.
pub(super) fn labels(
    ui: &Ui,
    area: Rect,
    name: &str,
    detail: &str,
    above: Option<Icon>,
    muted: Color32,
    theme: &Theme,
) {
    let painter = ui.painter_at(area);
    let centered = above.is_some();
    let width = if centered {
        (area.width() - 16.).max(0.)
    } else {
        area.width().max(0.)
    };
    let measure = |s: &str, role: TextRole, extra: f32, color| {
        let mut font = theme.text_font(role);
        font.size += extra;
        let full = painter.layout_no_wrap(s.to_owned(), font.clone(), color);
        if full.size().x <= width {
            return full;
        }
        font.size = (font.size * width / full.size().x)
            .floor()
            .max(theme.text_size(role));
        let mut job = egui::text::LayoutJob::simple_singleline(s.to_owned(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    };
    let large = area.height() >= 112.;
    let title = measure(
        name,
        TextRole::Title,
        if large { 3. } else { 2. },
        theme.text,
    );
    let dimensions = measure(detail, TextRole::Body, 2., muted);
    let between = theme.space(if large { Space::P4 } else { Space::P2 });
    let lines = title.size().y + between + dimensions.size().y;
    let mut top = area.center().y - lines * 0.5;
    if let Some(symbol) = above {
        let gap = (area.height() * 0.1 - 4.).clamp(3., 12.);
        let side = (area.height() * 0.34)
            .clamp(24., 46.)
            .min(area.height() - lines - gap - 10.);
        if side >= 20. {
            top += (side + gap) * 0.5;
            let center = pos2(area.center().x, top - gap - side * 0.5);
            let glyph = Rect::from_center_size(center, Vec2::splat(side));
            crate::icons::paint(&painter, glyph, symbol, theme.text);
        }
    }
    for (label, ink) in [(title, theme.text), (dimensions, muted)] {
        let x = if centered {
            area.center().x - label.size().x * 0.5
        } else {
            area.left()
        };
        let at = pos2(x.round(), top.round());
        top += label.size().y + between;
        painter.galley(at, label, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::button::testkit::Bench;

    #[test]
    fn tall_preset_rows_fit_the_space_after_the_real_header_and_resume_row() {
        for (width, room, columns) in [
            (323., 403., 2),
            (410., 731., 2),
            (410., 643., 2),
            (610., 572., 2),
            (805., 917., 2),
            (1089., 632., 4),
        ] {
            let rect = Rect::from_min_size(pos2(16., 78.), vec2(width, room));
            let minimum = 169_f32.min((width - 12.) * 0.5);
            let layout = grid(rect, minimum, 8, true);
            assert_eq!(layout.columns, columns);
            assert_eq!(layout.rows * columns, 8);
            let end = layout.rows as f32 * (layout.height + layout.gap) - layout.gap;
            assert!(end <= room);
            let across = columns as f32 * (layout.cell + layout.gap) - layout.gap;
            assert!((across - width).abs() < 0.1);
            assert!(layout.cell >= minimum);
            assert!((92.0..=158.0).contains(&layout.height));
        }
    }

    #[test]
    fn desktop_and_short_landscape_keep_their_spacing_and_column_count() {
        for width in [280., 560., 675., 840., 1180.] {
            for mobile in [true, false] {
                let rect = Rect::from_min_size(pos2(0., 0.), vec2(width, 0.));
                let layout = grid(rect, 124., 8, mobile);
                assert_eq!(
                    (layout.columns, layout.rows, layout.cell),
                    preset_grid(width, 124., 8)
                );
                assert_eq!(layout.gap, 10.);
                let old = if mobile {
                    if layout.cell < 164. { 76. } else { 86. }
                } else if width < 440. {
                    56.
                } else {
                    68.
                };
                assert_eq!(layout.height, old);
            }
        }
    }

    #[test]
    fn the_measured_dimension_line_and_glyph_fit_even_the_small_phone_card() {
        let mut bench = Bench::new();
        for size in [
            vec2(139., 76.),
            vec2(156., 93.),
            vec2(198., 145.),
            vec2(395., 158.),
        ] {
            let area = Rect::from_min_size(pos2(20., 32.), size);
            let (_, output) = bench.frame(Density::Touch, Vec::new(), |ui, theme| {
                labels(
                    ui,
                    area,
                    "World Space",
                    "2894 by 4093 px",
                    Some(Icon::Cube),
                    theme.text_muted(),
                    theme,
                );
            });
            let find = |value: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|shape| {
                        let egui::Shape::Text(text) = &shape.shape else {
                            return None;
                        };
                        if text.galley.text() != value {
                            return None;
                        }
                        assert!(!text.galley.elided);
                        Some(Rect::from_min_size(text.pos, text.galley.size()))
                    })
                    .expect("visible text")
            };
            let name = find("World Space");
            let detail = find("2894 by 4093 px");
            assert!(area.contains_rect(name) && area.contains_rect(detail));
            assert!(name.top() >= area.top() + 20., "room for the line icon");
            assert!(name.bottom() < detail.top());
        }
    }
}
