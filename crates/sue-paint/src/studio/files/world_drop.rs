//! Only a drop on the canvas being arranged targets the selected camera.
//! File commands, multiple imports and editing a source keep flat placement.

use super::{AppletContext, Entity, EntityId, Path, SuePaint};
use crate::anim::setup;
use crate::panels::tool_property::world::Mode;
use crate::three::world;
use egui::Pos2;

#[derive(Clone, Copy)]
pub(super) enum Landing {
    Flat(Pos2),
    World(EntityId, Pos2),
}

impl SuePaint {
    pub(crate) fn open_dropped_at(&mut self, cx: &mut AppletContext<'_>, path: &Path, at: Pos2) {
        let landing = match self.layer() {
            Some(id) if world::is_world(&cx.world.arena, id) => Landing::World(id, at),
            _ => Landing::Flat(at),
        };
        self.open_at(cx, path, true, Some(landing));
    }

    pub(super) fn drop_drawing(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        world: EntityId,
        layer: Entity,
        point: Pos2,
    ) -> Result<bool, String> {
        let arena = &cx.world.arena;
        let view = self
            .view3d_now(arena, world)
            .ok_or_else(|| tr!("world-model-pick"))?;
        let member = layer.id();
        let edit = world::import::drawing(
            arena,
            picture,
            world,
            &view,
            self.stage_frame(arena).as_ref(),
            layer,
            [point.x, point.y],
        )?;
        let edit = setup::with_layer_track(arena, picture, member, edit);
        if !Self::apply(cx, edit) {
            return Ok(false);
        }
        if let Some(doc) = self.doc_mut() {
            doc.mask_edit = false;
            doc.set_selection(None);
        }
        self.focus_world(&cx.world.arena, world, Some(member));
        self.extras.world.mode = Mode::Move;
        Ok(true)
    }
}
