//! A strip of collapsed palettes can outgrow either axis of the screen.
//! Keep every target whole and reachable by pen as well as by wheel.
//! The scroll position belongs to this view, not to a saved workspace.

use super::{Id, Rect, Theme, Ui, Vec2, WmIcon, chrome_button, pos2, vec2};

#[derive(Clone, Copy, Default)]
struct Scroll {
    first: usize,
    remainder: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Page {
    pub(super) first: usize,
    pub(super) count: usize,
    pub(super) inset: f32,
    pub(super) side: f32,
}

impl Page {
    fn fit(items: usize, span: f32, pitch: f32, gaps: usize, first: usize) -> Self {
        let span = span.max(0.0);
        let needed = items as f32 * pitch + 6.0 * gaps as f32 + 6.0;
        if items == 0 || span >= needed {
            return Self {
                first: 0,
                count: items,
                inset: 6.0,
                side: 26.0,
            };
        }
        // At least one slot between the two arrows, even when folded
        // beside a wide group in a very small window.
        let arrow = 28.0_f32.min(span / 3.0);
        let middle = (span - arrow * 2.0).max(0.0);
        let count = (((middle + (pitch - 26.0)) / pitch) as usize).clamp(1, items);
        let side = 26.0_f32.min(middle);
        let extent = side + (count - 1) as f32 * pitch;
        Self {
            first: first.min(items - count),
            count,
            inset: (span - extent) * 0.5,
            side,
        }
    }
}

/// `rect` is the strip below the fold controls, or the whole folded row.
pub(super) fn page(
    ui: &mut Ui,
    rect: Rect,
    vertical: bool,
    label: &str,
    items: usize,
    gaps: usize,
    theme: &Theme,
) -> Page {
    let span = if vertical {
        rect.height()
    } else {
        rect.width()
    };
    let pitch = if vertical { 32.0 } else { 30.0 };
    let id = Id::unique(("sue-dock-icon-page", label));
    let mut scroll = ui.data(|d| d.get_temp::<Scroll>(id)).unwrap_or_default();
    let mut page = Page::fit(items, span, pitch, gaps, scroll.first);
    if page.count >= items {
        ui.data_mut(|d| {
            d.remove::<Scroll>(id);
        });
        return page;
    }
    let last = items - page.count;
    let arrow = 28.0_f32.min(span.max(0.0) / 3.0);
    let button = |end| {
        let offset = if end { span - arrow * 0.5 } else { arrow * 0.5 };
        let (center, size) = if vertical {
            (
                pos2(rect.center().x, rect.top() + offset),
                vec2(rect.width(), arrow),
            )
        } else {
            (
                pos2(rect.left() + offset, rect.center().y),
                vec2(arrow, rect.height()),
            )
        };
        Rect::from_center_size(center, size)
    };
    let (back, more) = if vertical {
        (WmIcon::ChevronUp, WmIcon::ChevronDown)
    } else {
        (WmIcon::ChevronLeft, WmIcon::ChevronRight)
    };
    let start = page.first;
    if chrome_button(
        ui,
        button(false),
        back,
        &format!("icons-back-{label}"),
        &tr!("dock-icons-earlier"),
        theme,
    ) {
        page.first = if start == 0 {
            last
        } else {
            start.saturating_sub(page.count)
        };
        scroll.remainder = 0.0;
    }
    if chrome_button(
        ui,
        button(true),
        more,
        &format!("icons-more-{label}"),
        &tr!("dock-icons-later"),
        theme,
    ) {
        page.first = if start == last {
            0
        } else {
            (start + page.count).min(last)
        };
        scroll.remainder = 0.0;
    }
    if ui.rect_contains_pointer(rect) {
        let delta = ui.input_mut(|input| {
            if input.modifiers.ctrl || input.modifiers.command {
                return 0.0;
            }
            let delta = input.smooth_scroll_delta;
            input.smooth_scroll_delta = Vec2::ZERO;
            if delta.x.abs() > delta.y.abs() {
                delta.x
            } else {
                delta.y
            }
        });
        scroll.remainder -= delta;
        let steps = (scroll.remainder / 20.0) as isize;
        if steps != 0 {
            page.first = page.first.saturating_add_signed(steps).min(last);
            scroll.remainder -= steps as f32 * 20.0;
        }
    }
    scroll.first = page.first;
    ui.data_mut(|d| d.insert_temp(id, scroll));
    if page.first != start {
        ui.ctx().request_repaint();
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_palette_fits_on_a_whole_page_even_after_resizing() {
        for (pitch, gaps) in [(32.0, 0), (30.0, 5)] {
            for span in [21.0, 82.0, 130.0, 510.0, 648.0, 810.0, 3200.0] {
                let mut seen = [false; 32];
                for first in 0..=32 {
                    let page = Page::fit(32, span, pitch, gaps, first);
                    assert!(page.count > 0 && page.first + page.count <= 32);
                    let end = page.inset + (page.count - 1) as f32 * pitch + page.side;
                    assert!(end <= span + 0.01);
                    seen[page.first..page.first + page.count].fill(true);
                }
                assert!(seen.iter().all(|seen| *seen));
            }
        }
    }
}
