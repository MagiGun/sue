//! Moving, aligning and toggling layers.

use sue_core::{EntityId, Value};
use sue_model::picture;
use sue_wm::{AppletContext, ArenaEdit};

use super::SuePaint;
use crate::doc;

impl SuePaint {
    /// Edit, Align/Distribute: moves the current layer so its drawn
    /// pixels line up with the canvas's `edge` (left, hcenter, right, top,
    /// vcenter or bottom), one undo step.
    pub(crate) fn align_layer(&mut self, edge: &str, cx: &mut AppletContext<'_>) {
        let Some(info) = self.layer_info(&cx.world.arena) else {
            return;
        };
        let Some(size) = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .and_then(picture::size)
        else {
            return;
        };
        let Some(raster) = doc::raster(&cx.world.arena, info.id) else {
            return;
        };
        let Some(bytes) = raster.bytes() else {
            return;
        };
        let (width, height) = (raster.width() as usize, raster.height() as usize);
        let mut bounds: Option<[usize; 4]> = None;
        for y in 0..height {
            for x in 0..width {
                if bytes[(y * width + x) * 4 + 3] > 0 {
                    let b = bounds.get_or_insert([x, y, x, y]);
                    b[0] = b[0].min(x);
                    b[1] = b[1].min(y);
                    b[2] = b[2].max(x);
                    b[3] = b[3].max(y);
                }
            }
        }
        let Some([left, top, right, bottom]) = bounds else {
            cx.notify(tr!("nothing-drawn-to-align"));
            return;
        };
        let [ox, oy] = info.style.offset;
        let (left, top) = (left as i64 + ox, top as i64 + oy);
        let (right, bottom) = (right as i64 + 1 + ox, bottom as i64 + 1 + oy);
        let (w, h) = (i64::from(size[0]), i64::from(size[1]));
        let (key, by) = match edge {
            "left" => (picture::X, -left),
            "hcenter" => (picture::X, (w - (right - left)) / 2 - left),
            "right" => (picture::X, w - right),
            "top" => (picture::Y, -top),
            "vcenter" => (picture::Y, (h - (bottom - top)) / 2 - top),
            _ => (picture::Y, h - bottom),
        };
        if by != 0 {
            let now = if key == picture::X { ox } else { oy };
            Self::apply(cx, doc::set(info.id, key, now + by));
        }
    }

    /// Deletes the vector lines the Object tool picked, as one step.
    pub(crate) fn delete_picked_lines(&mut self, cx: &mut AppletContext<'_>) {
        let Some((layer, picked)) = self.picked_lines.take() else {
            return;
        };
        let Some(before) = doc::raster(&cx.world.arena, layer)
            .and_then(|raster| raster.bytes())
            .map(<[u8]>::to_vec)
        else {
            return;
        };
        let geometry = crate::vector::geometry(&cx.world.arena, layer);
        let lines: Vec<crate::vector::Line> = crate::vector::lines(&geometry)
            .into_iter()
            .enumerate()
            .filter(|(index, _)| !picked.contains(index))
            .map(|(_, line)| line)
            .collect();
        let Some(raster) = doc::raster_mut(&mut cx.world.arena, layer) else {
            return;
        };
        let (width, height) = (raster.width(), raster.height());
        if let Some(painted) = crate::vector::render(&lines, width, height)
            && let (Some(into), Some(from)) = (raster.bytes_mut(), painted.bytes())
        {
            into.copy_from_slice(from);
        }
        let pixels = doc::raster(&cx.world.arena, layer).and_then(|raster| {
            let patch = doc::diff_patch(&before, raster.bytes()?, width, height)?;
            Some(sue_core::txn::RasterEdit::new(
                layer,
                tr!("delete-lines"),
                vec![patch],
            ))
        });
        let edit = crate::vector::keep(
            &mut cx.world.arena,
            layer,
            geometry,
            &lines,
            pixels,
            &tr!("delete-lines"),
        );
        cx.record(ArenaEdit(edit));
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }

    /// All layer ordering commands share folder placement with explicit drops.
    pub(crate) fn shift_layer(&mut self, cx: &mut AppletContext<'_>, by: crate::anim::LayerShift) {
        let (Some(picture), Some(layer)) = (self.picture(), self.layer()) else {
            return;
        };
        if let Some(edit) = crate::anim::shift_layer(&cx.world.arena, picture, layer, by) {
            Self::apply(cx, edit);
        }
    }

    /// Flips a property of the current layer, and sets every picked layer
    /// the same way (Clip Studio Paint's lock, show and the other switches
    /// work on every picked layer), as one step.
    pub(crate) fn toggle_layer(&mut self, cx: &mut AppletContext<'_>, key: &str, default: bool) {
        let Some(layer) = self.layer() else {
            return;
        };
        let now = cx
            .world
            .arena
            .get_by_id(layer)
            .ok()
            .and_then(|entity| entity.property(key))
            .and_then(Value::as_bool)
            .unwrap_or(default);
        let ids = self.picked_layers(&cx.world.arena);
        if let Some(edit) = doc::set_layers(&cx.world.arena, &ids, key, !now) {
            Self::apply(cx, edit);
        }
    }

    /// The current layer and the layers picked with it, bottom first.
    pub(crate) fn picked_layers(&self, arena: &sue_core::Arena) -> Vec<EntityId> {
        let (Some(picture), Some(doc)) = (self.picture(), self.doc()) else {
            return Vec::new();
        };
        doc::layers(arena, picture)
            .into_iter()
            .map(|info| info.id)
            .filter(|id| doc.layer == Some(*id) || doc.picked.contains(id))
            .collect()
    }

    /// Delete Layer: the current layer and every picked one, a folder with
    /// what it holds and an animation folder with its tracks, as one step.
    /// Sue never asks first: Undo brings everything back.
    pub(crate) fn delete_layers(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let ids = self.picked_layers(&cx.world.arena);
        let arena = &cx.world.arena;
        let gone = doc::with_members(arena, picture, &ids);
        let (edit, replacement) = match ids[..] {
            [] => return,
            [folder] if doc::is_folder(arena, folder) => {
                (crate::anim::delete_folder(arena, picture, folder), None)
            }
            _ => match doc::delete_layers(arena, picture, &ids) {
                Ok(edit) => crate::anim::cels::without_layers(arena, picture, &gone, edit),
                Err(error) => return cx.fail(error),
            },
        };
        let stack = doc::layers(arena, picture);
        // Fall back to the layer under the lowest one deleted.
        let next = stack
            .iter()
            .position(|info| gone.contains(&info.id))
            .and_then(|lowest| stack[..lowest].last())
            .or_else(|| stack.iter().find(|info| !gone.contains(&info.id)))
            .map(|info| info.id);
        if Self::apply(cx, edit)
            && let Some(doc) = self.doc_mut()
        {
            doc.layer = replacement.or(next);
            doc.picked.clear();
            doc.mask_edit = false;
            if replacement.is_some() {
                self.clean.insert(picture, u64::MAX);
            }
        }
    }
}

impl SuePaint {
    /// Change Palette Color: the offered color named `name` (`none`: No
    /// Palette Color) on the current and every picked layer, one step.
    pub(crate) fn set_palette_color_named(&mut self, cx: &mut AppletContext<'_>, name: &str) {
        let color = doc::named_palette_color(name);
        if color.is_none() && name != "none" {
            return;
        }
        let ids = self.picked_layers(&cx.world.arena);
        if let Some(edit) = doc::set_palette_color(&cx.world.arena, &ids, color) {
            Self::apply(cx, edit);
        }
    }
}
