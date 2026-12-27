//! Object edits and topology changes share the same undoable frame update.

use super::{Edit, SuePaint, is_frame_folder};
use crate::{
    doc,
    manga::{
        self, Panel,
        style::{self, Style},
    },
};
use sue_core::{
    Arena, EntityId, PixelFormat, RasterTile2D,
    txn::{ReplaceComponent, SetProperty},
};
use sue_wm::AppletContext;

/// For a mixed selection, only propagate the control the artist changed.
fn restyle(styles: &mut [Style], picked: &[usize], before: Style, after: Style) {
    for &index in picked {
        let Some(style) = styles.get_mut(index) else {
            continue;
        };
        if before.color != after.color {
            style.color = after.color;
        }
        if before.width != after.width {
            style.width = after.width;
        }
        if before.edge != after.edge {
            style.edge = after.edge;
        }
    }
}

impl SuePaint {
    pub(crate) fn change_frame_style(
        &self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        picked: &[usize],
        before: Style,
        after: Style,
    ) {
        if before == after || picked.is_empty() || self.layer() != Some(layer) {
            return;
        }
        let arena = &cx.world.arena;
        let Some(panels) = Self::frame_of(arena, layer) else {
            return;
        };
        let Ok(source) = arena.get_by_id(layer) else {
            return;
        };
        let mut styles = style::read(source, panels.len());
        restyle(&mut styles, picked, before, after);
        self.apply_styled_frames(cx, layer, &panels, &styles, &tr!("edit-frame"));
    }

    pub(super) fn apply_styled_frames(
        &self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        panels: &[Panel],
        styles: &[Style],
        label: &str,
    ) -> bool {
        self.styled_frame_edit(&cx.world.arena, layer, panels, styles, label, None)
            .is_some_and(|edit| Self::apply(cx, edit))
    }

    /// A copy's target layer and mask are spawned earlier in this same
    /// transaction, so read their original properties from the source.
    pub(super) fn styled_frame_edit(
        &self,
        arena: &Arena,
        layer: EntityId,
        panels: &[Panel],
        styles: &[Style],
        label: &str,
        copy: Option<(EntityId, EntityId)>,
    ) -> Option<Edit> {
        if styles.len() != panels.len() {
            return None;
        }
        let (_, size @ [width, height], paper) = self.page(arena)?;
        let source = arena.get_by_id(layer).ok()?;
        let (target, mask) = match copy {
            Some((line, mask)) => (line, Some(mask)),
            None => (
                layer,
                doc::folder_of(arena, layer)
                    .filter(|folder| is_frame_folder(arena, *folder))
                    .and_then(|folder| doc::mask_of(arena, folder)),
            ),
        };
        let mut edit = Edit::new(label);
        let (pixels, coverage) =
            style::render(panels, size, styles, mask.is_none().then_some(paper));
        if let (Some(mask), Some(coverage)) = (mask, coverage)
            && doc::raster(arena, mask).and_then(RasterTile2D::bytes) != Some(coverage.as_slice())
        {
            let raster =
                RasterTile2D::from_bytes(width, height, PixelFormat::Gray8, coverage).ok()?;
            edit = edit.then(ReplaceComponent::new(mask, raster, label));
        }
        // Leave the original property text untouched on style-only edits.
        if Self::frame_of(arena, layer).as_deref() != Some(panels) {
            edit = edit.then(SetProperty::new(
                target,
                manga::PANELS,
                manga::encode_panels(panels),
            ));
        }
        let saved = source.property(style::STYLES);
        let base = Style::base(source);
        if styles.iter().all(|style| *style == base) {
            if saved.is_some() {
                edit = edit.then(SetProperty::remove(target, style::STYLES));
            }
        } else {
            let encoded = style::encode(styles);
            if saved != Some(&encoded) {
                edit = edit.then(SetProperty::new(target, style::STYLES, encoded));
            }
        }
        let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).ok()?;
        Some(edit.then(ReplaceComponent::new(target, raster, label)))
    }
}

#[cfg(test)]
mod tests;
