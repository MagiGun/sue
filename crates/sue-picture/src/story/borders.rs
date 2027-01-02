//! Page guides in canvas pixels. The usual uniform inset stays in
//! millimeters until the artist sets a width, height or center offset.

use super::{Borders, DEFAULT_BLEED_MM, DEFAULT_INNER_MM, Edit, PAGE_BLEED, PAGE_INNER};
use sue_core::txn::SetProperty;
use sue_core::{Entity, EntityId, Value};

/// Width, height, X offset and Y offset in canvas pixels (Float).
const INNER_KEYS: [&str; 4] = [
    "page.inner.width",
    "page.inner.height",
    "page.inner.offset_x",
    "page.inner.offset_y",
];

/// A custom border measured from the center of the trimmed page.
/// Positive offsets move it to the right and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InnerBorder {
    pub size: [f64; 2],
    pub offset: [f64; 2],
}

impl InnerBorder {
    pub(super) fn of(page: &Entity) -> Option<Self> {
        let [width, height, x, y] = INNER_KEYS.map(|key| {
            page.property(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
        });
        Some(Self {
            size: [width?, height?],
            offset: [x?, y?],
        })
    }

    pub(super) fn clear(edit: Edit, page: EntityId) -> Edit {
        INNER_KEYS
            .into_iter()
            .fold(edit, |edit, key| edit.then(SetProperty::remove(page, key)))
    }

    /// Fit the border without shifting its center unless one of its
    /// sides would fall outside the trim.
    #[must_use]
    pub fn fitted(mut self, trim: [f64; 2]) -> Self {
        for (axis, available) in trim.into_iter().enumerate() {
            self.size[axis] = self.size[axis].max(1.0).min(available);
            let room = (available - self.size[axis]) / 2.0;
            self.offset[axis] = self.offset[axis].clamp(-room, room);
        }
        self
    }
}

/// Page settings shared by the creation dialog, live preview and saved guides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderSettings {
    pub bleed_mm: f64,
    pub inset_mm: f64,
    pub inner: Option<InnerBorder>,
}

impl Default for BorderSettings {
    fn default() -> Self {
        Self {
            bleed_mm: DEFAULT_BLEED_MM,
            inset_mm: DEFAULT_INNER_MM,
            inner: None,
        }
    }
}

impl BorderSettings {
    #[must_use]
    pub fn of(page: &Entity) -> Self {
        let number = |key| {
            page.property(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite())
        };
        Self {
            bleed_mm: number(PAGE_BLEED).unwrap_or(DEFAULT_BLEED_MM),
            inset_mm: number(PAGE_INNER).unwrap_or(DEFAULT_INNER_MM),
            inner: InnerBorder::of(page),
        }
    }

    /// The maximum bleed or uniform inset is a quarter of the short side.
    #[must_use]
    pub fn trim_size(self, canvas: [u32; 2], dpi: f64) -> [f64; 2] {
        let most = f64::from(canvas[0].min(canvas[1])) / 4.0;
        let bleed = (self.bleed_mm * (dpi / 25.4)).clamp(0.0, most);
        canvas.map(|side| f64::from(side) - 2.0 * bleed)
    }

    #[must_use]
    pub fn dimensions(self, canvas: [u32; 2], dpi: f64) -> InnerBorder {
        let trim = self.trim_size(canvas, dpi);
        if let Some(inner) = self.inner {
            return inner.fitted(trim);
        }
        let most = f64::from(canvas[0].min(canvas[1])) / 4.0;
        let inset = (self.inset_mm * (dpi / 25.4)).clamp(0.0, most);
        InnerBorder {
            size: trim.map(|side| side - 2.0 * inset),
            offset: [0.0; 2],
        }
    }

    /// Use the same coordinates for the page guide, frame snapping and print preview.
    #[must_use]
    pub fn borders(self, canvas: [u32; 2], dpi: f64) -> Borders {
        let rect = |[w, h]: [f64; 2], [x, y]: [f64; 2]| {
            let [cw, ch] = canvas.map(f64::from);
            let left = (cw - w) / 2.0 + x;
            let top = (ch - h) / 2.0 + y;
            [left, top, left + w, top + h].map(|v| v as f32)
        };
        let inner = self.dimensions(canvas, dpi);
        Borders {
            trim: rect(self.trim_size(canvas, dpi), [0.0; 2]),
            inner: rect(inner.size, inner.offset),
        }
    }

    /// Add the page properties to the caller's single undo step.
    #[must_use]
    pub fn write(self, edit: Edit, page: EntityId) -> Edit {
        let mut edit = edit
            .then(SetProperty::new(page, PAGE_BLEED, self.bleed_mm))
            .then(SetProperty::new(page, PAGE_INNER, self.inset_mm));
        if let Some(InnerBorder {
            size: [w, h],
            offset: [x, y],
        }) = self.inner
        {
            for (key, value) in INNER_KEYS.into_iter().zip([w, h, x, y]) {
                edit = edit.then(SetProperty::new(page, key, value));
            }
        }
        edit
    }
}

#[cfg(test)]
mod tests;
