//! Check the saved ink, which is what the export contains even if the
//! original typeface is unavailable on this machine.

use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_wm::{Theme, fonts};

use super::{Layout, warning};
use crate::dialogs::preflight::{canvas_bounds, visible_text};

#[derive(Clone, Debug)]
struct TextArea {
    name: String,
    top: f64,
    bottom: f64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Review {
    areas: Vec<TextArea>,
    clipped: Option<String>,
    unavailable: Option<String>,
    missing: Option<String>,
    waiting: bool,
}

impl Review {
    pub(super) fn read(arena: &Arena, canvas: EntityId, size: [u32; 2]) -> Self {
        let mut review = Self::default();
        for layer in crate::doc::layers(arena, canvas) {
            let Some(ink) = visible_text(arena, layer) else {
                continue;
            };
            review.waiting |= ink.waiting;
            if let Some(font) = ink.unavailable {
                review.unavailable.get_or_insert(font);
            }
            if ink.missing {
                review.missing.get_or_insert_with(|| ink.name.clone());
            }
            if let Some(bounds) = ink.bounds {
                review.insert(ink.name, bounds, ink.offset, size);
            }
        }
        review
    }

    pub(super) fn insert(
        &mut self,
        name: String,
        bounds: [f32; 4],
        offset: [i64; 2],
        size: [u32; 2],
    ) {
        let [w, h] = size.map(f64::from);
        let [left, top, right, bottom] = canvas_bounds(bounds, offset);
        if left < 0.0 || top < 0.0 || right > w || bottom > h {
            self.clipped.get_or_insert_with(|| name.clone());
        }
        if right > 0.0 && left < w && bottom > 0.0 && top < h {
            self.areas.push(TextArea {
                name,
                top: top.max(0.0),
                bottom: bottom.min(h),
            });
        }
    }

    pub(super) fn fonts_changed(&self) -> bool {
        self.waiting && fonts::ready()
    }

    /// Find the next seam strictly inside a text area. Touching its edge
    /// is fine. Derive the index directly, even on very long strips.
    pub(super) fn next_cut(&self, layout: Layout, after: u32) -> Option<(u32, &str)> {
        let height = f64::from(layout.size[1]);
        let cut = f64::from(layout.cut) * f64::from(layout.from[1]);
        let find = |after: u32| {
            self.areas
                .iter()
                .filter_map(|area| {
                    let first = (area.top * height / cut).floor() as u32 + 1;
                    let i = first.max(after.saturating_add(1));
                    (i < layout.pieces() && f64::from(i) * cut < area.bottom * height)
                        .then_some((i, area.name.as_str()))
                })
                .min_by_key(|(index, _)| *index)
        };
        find(after).or_else(|| find(0))
    }

    pub(super) fn has_warnings(&self) -> bool {
        self.clipped.is_some() || self.unavailable.is_some() || self.missing.is_some()
    }

    pub(super) fn warnings(&self, ui: &mut Ui, theme: &Theme) {
        if self.waiting {
            super::note(ui, &tr!("webtoon-checking-fonts"), theme);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(150));
        }
        if let Some(name) = &self.clipped {
            warning(ui, tr!("webtoon-clipped-text", name = name), theme);
        }
        if let Some(name) = &self.unavailable {
            warning(ui, tr!("webtoon-font-unavailable", name = name), theme);
        }
        if let Some(name) = &self.missing {
            warning(ui, tr!("webtoon-glyphs", name = name), theme);
        }
    }
}
