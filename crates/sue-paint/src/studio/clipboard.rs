//! Copy and paste, and pasting a material.

use sue_core::txn::SpawnEntity;
use sue_core::{Arena, CHILD, Entity, EntityId, PixelFormat, RasterTile2D, Relation};
use sue_model::picture;
use sue_wm::AppletContext;

use super::{Clip, SuePaint};
use crate::{anim, doc};

impl Clip {
    pub(crate) fn is_transparent(&self) -> bool {
        self.raster
            .bytes()
            .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 0))
    }
}

impl SuePaint {
    /// Puts `material` on the canvas as a new layer above the current one,
    /// in the drawing color.
    pub(crate) fn paste_material(
        &mut self,
        cx: &mut AppletContext<'_>,
        material: &crate::materials::Material,
    ) {
        self.paste_material_at(cx, material, None);
    }

    pub(crate) fn paste_material_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        material: &crate::materials::Material,
        at: Option<[f32; 2]>,
    ) -> bool {
        match material.placement {
            crate::materials::Placement::Pose => {
                self.apply_pose_material(cx, material);
                return true;
            }
            crate::materials::Placement::Layers => {
                self.apply_template(cx, material);
                return true;
            }
            crate::materials::Placement::Model => {
                self.place_model_material(cx, material);
                return true;
            }
            crate::materials::Placement::Cover | crate::materials::Placement::Fit => {}
        }
        let Some(picture) = self.picture() else {
            return false;
        };
        let Some(size) = cx
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(picture::size)
        else {
            return false;
        };
        // A picture registered with its own paste settings (FGV-48):
        // scaled, tiled or not, its layer at the top or above the current.
        let props = match &material.source {
            crate::materials::Source::File(path) => {
                crate::material_props::MaterialProps::read(path)
            }
            crate::materials::Source::Builtin(_) => None,
        }
        .filter(|_| material.placement == crate::materials::Placement::Fit);
        let raster = match &props {
            Some(props) => crate::materials::picture(material, size, self.drawing_color())
                .and_then(|tile| props.paste_at(&tile, size, at)),
            None if at.is_some() && material.placement == crate::materials::Placement::Fit => {
                crate::materials::picture(material, [512, 512], self.drawing_color())
                    .and_then(|tile| crate::materials::placed(&tile, size, at))
            }
            None => crate::materials::layer(material, size, self.drawing_color()),
        };
        let Some(raster) = raster else {
            cx.fail(tr!("cannot-read-the-material", name = material.name));
            return false;
        };
        let above = match props.map(|props| props.order) {
            Some(crate::material_props::Order::Top) => doc::layers(&cx.world.arena, picture)
                .last()
                .map(|info| info.id),
            _ => self.layer(),
        };
        match doc::add_layer_pixels(
            &cx.world.arena,
            picture,
            above,
            crate::localize(&material.name),
            raster,
        ) {
            Ok((spawn, id)) => {
                let added = Self::apply(
                    cx,
                    doc::Edit::new(tr!("paste-2", name = material.name)).then(spawn),
                );
                if added && let Some(doc) = self.doc_mut() {
                    doc.layer = Some(id);
                }
                added
            }
            Err(error) => {
                cx.fail(error);
                false
            }
        }
    }

    /// Copies the selected pixels of the current layer.
    pub(crate) fn copy(&mut self, cx: &mut AppletContext<'_>) -> bool {
        let arena = &cx.world.arena;
        let Some(info) = self.layer_info(arena) else {
            return false;
        };
        let Some(raster) = doc::raster(arena, info.id) else {
            cx.fail(tr!("only-raster-layers-can-copied"));
            return false;
        };
        let Some(selection) = self.selection_or_all(arena) else {
            return false;
        };
        let Some([x0, y0, x1, y1]) = selection.bounds() else {
            return false;
        };
        let (width, height) = (x1 - x0, y1 - y0);
        let mut pixels = vec![0_u8; (width * height * 4) as usize];
        let Some(bytes) = raster.bytes() else {
            return false;
        };
        let [ox, oy] = info.style.offset;
        for y in 0..height {
            for x in 0..width {
                let (lx, ly) = (i64::from(x0 + x) - ox, i64::from(y0 + y) - oy);
                if lx < 0
                    || ly < 0
                    || lx >= i64::from(raster.width())
                    || ly >= i64::from(raster.height())
                {
                    continue;
                }
                let from = ((ly as u32 * raster.width() + lx as u32) * 4) as usize;
                let to = ((y * width + x) * 4) as usize;
                pixels[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
                let cover = selection.at(x0 + x, y0 + y);
                pixels[to + 3] = (f32::from(pixels[to + 3]) * cover).round() as u8;
            }
        }
        match RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels) {
            Ok(raster) => {
                self.clipboard = Some(Clip {
                    raster,
                    origin: [x0, y0],
                    cel: anim::cel_folder(arena, info.id).is_some(),
                });
                true
            }
            Err(_) => false,
        }
    }

    /// Offers the copied pixels to other programs as well, through the
    /// system clipboard. Pasting inside Sue Paint reads its own copy, so
    /// nothing is lost when the system clipboard cannot be reached.
    pub(crate) fn share_clipboard(&self) {
        // The internal clipboard already owns these pixels. Only the
        // desktop publisher needs a second allocation for the OS job.
        if !sue_platform::HAS_IMAGE_CLIPBOARD {
            return;
        }
        let Some(raster) = self.clipboard.as_ref().map(|copied| &copied.raster) else {
            return;
        };
        let Some(pixels) = raster.bytes() else {
            return;
        };
        sue_platform::copy_image(raster.width(), raster.height(), pixels.to_vec());
    }

    /// An explicit desktop paste may carry a picture copied in a different
    /// app. Action playback and headless runs never read the OS clipboard.
    pub(crate) fn paste_command(&mut self, cx: &mut AppletContext<'_>) {
        let name = tr!("pasted");
        if cx.view.interactive
            && !self.auto.replaying
            && self.auto.recording.is_none()
            && let Some(raster) = sue_platform::paste_image()
            && !self
                .clipboard
                .as_ref()
                .is_some_and(|clip| matches_copy(&clip.raster, &raster))
        {
            let Some(picture) = self.picture() else {
                return;
            };
            let Some(size) = cx
                .world
                .arena
                .get_by_id(picture)
                .ok()
                .and_then(picture::size)
            else {
                return;
            };
            let entity = clipboard_layer(raster, size, &name);
            let id = entity.id();
            let edit = pasted_layer(&cx.world.arena, picture, self.layer(), entity, false);
            if Self::apply(cx, edit)
                && let Some(doc) = self.doc_mut()
            {
                doc.layer = Some(id);
                doc.picked.clear();
                doc.mask_edit = false;
                doc.set_selection(None);
                self.show_placed(picture, id);
            }
        } else if self.clipboard.is_some() {
            self.paste(cx, &name);
        } else if cx.view.interactive {
            cx.notify(tr!("paste-image-empty"));
        }
    }

    /// Pastes the copied pixels as a new layer above the current one.
    pub(crate) fn paste(&mut self, cx: &mut AppletContext<'_>, name: &str) {
        let (Some(picture), Some(clip)) = (self.picture(), self.clipboard.clone()) else {
            return;
        };
        let arena = &cx.world.arena;
        let Some([width, height]) = arena.get_by_id(picture).ok().and_then(picture::size) else {
            return;
        };
        let mut pixels = vec![0_u8; (width * height * 4) as usize];
        let source = clip.raster.bytes().unwrap_or_default();
        for y in 0..clip.raster.height() {
            for x in 0..clip.raster.width() {
                let (px, py) = (clip.origin[0] + x, clip.origin[1] + y);
                if px >= width || py >= height {
                    continue;
                }
                let from = ((y * clip.raster.width() + x) * 4) as usize;
                let to = ((py * width + px) * 4) as usize;
                pixels[to..to + 4].copy_from_slice(&source[from..from + 4]);
            }
        }
        let Ok(raster) = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels) else {
            return;
        };
        let layer = Entity::new(name, raster).with_class(sue_model::class::LAYER);
        let id = layer.id();
        let spawn = pasted_layer(arena, picture, self.layer(), layer, clip.cel);
        if Self::apply(cx, spawn)
            && let Some(doc) = self.doc_mut()
        {
            doc.layer = Some(id);
        }
    }
}

// A direct child of an animation folder is invisible until assigned
// to a frame. Keep copied cels there for duplication, but paste ordinary
// artwork just above the track. A regular folder cel still accepts
// layers inside it, as does any folder inside the cel.
fn pasted_layer(
    arena: &Arena,
    picture: EntityId,
    current: Option<EntityId>,
    layer: Entity,
    copied_cel: bool,
) -> SpawnEntity {
    let track = current.filter(|_| !copied_cel).and_then(|id| {
        if doc::is_folder(arena, id) {
            anim::is_animation_folder(arena, id).then_some(id)
        } else {
            anim::cel_folder(arena, id)
        }
    });
    let Some(track) = track else {
        return doc::landed(arena, picture, current, layer);
    };
    let id = layer.id();
    let order = doc::keys_above(arena, picture, Some(track), 1)
        .pop()
        .unwrap_or_default();
    let spawn =
        SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order));
    if let Some(outer) = doc::folder_of(arena, track) {
        spawn.with_relation(Relation::new(outer, doc::MEMBER, id))
    } else {
        spawn
    }
}

// When the operating system still holds Sue's own copy keep its original
// selection origin and the full-precision pixels from our internal clip.
fn matches_copy(a: &RasterTile2D, b: &RasterTile2D) -> bool {
    a.width() == b.width() && a.height() == b.height() && a.bytes() == b.bytes()
}

fn clipboard_layer(raster: RasterTile2D, page: [u32; 2], name: &str) -> sue_core::Entity {
    let at = egui::pos2(page[0] as f32 * 0.5, page[1] as f32 * 0.5);
    let offset = SuePaint::image_offset(at, page, [raster.width(), raster.height()]);
    let mut layer = sue_core::Entity::new(name, raster).with_class(sue_model::class::LAYER);
    for (key, value) in [picture::X, picture::Y].into_iter().zip(offset) {
        if value != 0 {
            layer = layer.with_property(key, value);
        }
    }
    layer
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::UndoStack;

    #[test]
    fn clipboard_warns_only_when_every_selected_pixel_is_transparent() {
        let clip = |alpha| Clip {
            raster: RasterTile2D::from_bytes(
                2,
                1,
                PixelFormat::Rgba8,
                vec![10, 20, 30, 0, 3, 4, 5, alpha],
            )
            .unwrap(),
            origin: [7, 4],
            cel: false,
        };
        assert!(clip(0).is_transparent());
        assert!(!clip(1).is_transparent());
    }

    #[test]
    fn clipboard_template_stays_visible_without_changing_cels_or_folder_cel_contents() {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (create, picture) = doc::create(&doc::NewPicture {
            width: 4,
            height: 4,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        history.apply(&mut arena, create).unwrap();
        let timeline = anim::new_timeline(&arena, picture, 24, 4);
        history.apply(&mut arena, timeline).unwrap();
        let track =
            anim::track_folder(&anim::timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (create, cel) = anim::new_cel(&arena, picture, track, 0).unwrap();
        history.apply(&mut arena, create).unwrap();
        let paste = |arena: &Arena, current, copied_cel| {
            let tile =
                RasterTile2D::from_bytes(4, 4, PixelFormat::Rgba8, [20, 30, 40, 255].repeat(16))
                    .unwrap();
            let layer = clipboard_layer(tile, [4, 4], "Template");
            let id = layer.id();
            (
                pasted_layer(arena, picture, Some(current), layer, copied_cel),
                id,
            )
        };
        for selected in [cel, track] {
            let (edit, template) = paste(&arena, selected, false);
            history.apply(&mut arena, edit).unwrap();
            assert_eq!(doc::folder_of(&arena, template), None);
            assert_eq!(doc::layers(&arena, picture).last().unwrap().id, template);
            let sequence = anim::timeline(&arena, picture).unwrap();
            assert_eq!(
                anim::cel_at(&sequence.tracks[0], sequence.rate, 0),
                Some(cel)
            );
            let view = anim::frame_view(&arena, picture, 0, None, None).unwrap();
            assert!(!view.hidden.contains(&template));
            history.undo(&mut arena).unwrap();
            assert!(doc::raster(&arena, template).is_none());
        }
        let (edit, duplicate) = paste(&arena, cel, true);
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(doc::folder_of(&arena, duplicate), Some(track));
        let (group, folder) = doc::new_folder(&arena, picture, Some(cel), true);
        history.apply(&mut arena, group).unwrap();
        assert_eq!(anim::cel_folder(&arena, folder), Some(track));
        for selected in [folder, cel] {
            let (edit, template) = paste(&arena, selected, false);
            history.apply(&mut arena, edit).unwrap();
            assert_eq!(doc::folder_of(&arena, template), Some(folder));
        }
    }

    #[test]
    fn clipboard_bitmap_retains_alpha_and_overhang_and_undo() {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (create, picture) = doc::create(&doc::NewPicture {
            width: 4,
            height: 6,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        history.apply(&mut arena, create).unwrap();
        let bytes = [55, 33, 11, 88].repeat(8 * 2);
        let tile = RasterTile2D::from_bytes(8, 2, PixelFormat::Rgba8, bytes.clone()).unwrap();
        let other = RasterTile2D::from_bytes(4, 4, PixelFormat::Rgba8, bytes.clone()).unwrap();
        assert!(matches_copy(&tile, &tile));
        assert!(!matches_copy(&tile, &other));
        let layer = clipboard_layer(tile, [4, 6], "Clipboard");
        let id = layer.id();
        let edit = doc::landed(&arena, picture, None, layer);
        history.apply(&mut arena, edit).unwrap();
        let info = doc::layers(&arena, picture)
            .into_iter()
            .find(|i| i.id == id)
            .unwrap();
        assert_eq!(info.style.offset, [-2, 2]);
        assert_eq!(doc::raster(&arena, id).unwrap().bytes().unwrap(), bytes);
        history.undo(&mut arena).unwrap();
        assert!(doc::raster(&arena, id).is_none());
        history.redo(&mut arena).unwrap();
        assert_eq!(doc::raster(&arena, id).unwrap().bytes().unwrap(), bytes);
    }
}
