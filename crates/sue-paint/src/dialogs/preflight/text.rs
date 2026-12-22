//! Lettering that will be exported. The saved raster still prints
//! when a typeface is unavailable on the machine doing the export.

use sue_core::{Arena, EntityId};
use sue_model::picture::LayerStyle;
use sue_wm::fonts;

use crate::{doc, lettering};

pub(in crate::dialogs) struct Ink {
    pub layer: EntityId,
    pub name: String,
    pub bounds: Option<[f32; 4]>,
    pub offset: [i64; 2],
    pub unavailable: Option<String>,
    pub missing: bool,
    pub waiting: bool,
}

pub(in crate::dialogs) fn canvas_bounds(bounds: [f32; 4], offset: [i64; 2]) -> [f64; 4] {
    let [x, y] = offset.map(|n| n as f64);
    let [left, top, right, bottom] = bounds.map(f64::from);
    [left + x, top + y, right + x, bottom + y]
}

pub(super) fn included(arena: &Arena, layer: &doc::LayerInfo) -> bool {
    let visible = |style: &LayerStyle| style.visible && !style.draft && style.opacity > 0.0;
    visible(&layer.style)
        && !doc::folders_around(arena, layer.id).iter().any(|id| {
            arena
                .get_by_id(*id)
                .is_ok_and(|folder| !visible(&LayerStyle::of(folder)))
        })
}

pub(in crate::dialogs) fn visible_text(arena: &Arena, layer: doc::LayerInfo) -> Option<Ink> {
    let entity = arena.get_by_id(layer.id).ok()?;
    let text = lettering::Lettering::of(entity)?;
    if text.content.trim().is_empty() || !included(arena, &layer) {
        return None;
    }
    let bundled = text.font.is_empty()
        || text.font.eq_ignore_ascii_case(fonts::SANS)
        || text.font.eq_ignore_ascii_case(fonts::MONO);
    let waiting = !bundled && !fonts::ready();
    let unavailable = !bundled && !waiting && fonts::find(&text.font).is_none();
    let measured = (!waiting && !unavailable)
        .then(|| sue_type::raster::measure_runs(&text.spec(), &text.runs()));
    Some(Ink {
        layer: layer.id,
        name: layer.name,
        bounds: lettering::area_of(entity).or_else(|| measured.and_then(|m| m.bounds)),
        offset: layer.style.offset,
        unavailable: unavailable.then_some(text.font),
        missing: measured.is_some_and(|m| m.missing > 0 || m.bounds.is_none()),
        waiting,
    })
}
