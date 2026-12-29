//! World controls address a plane by its folder. Painting always selects
//! the real raster at the playhead, so a hold edits the same drawing.

use super::{SuePaint, Tool, world};
use crate::anim;
use crate::panels::tool_property::world::CelAction;
use crate::three::world::cels;
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

impl SuePaint {
    pub(crate) fn world_frame(&self) -> u32 {
        self.doc()
            .filter(|_| self.timeline_on)
            .map_or(0, |d| d.frame)
    }

    pub(crate) fn key_target_layer(&self, arena: &Arena) -> Option<EntityId> {
        self.layer().map(|id| world::member(arena, id))
    }

    /// Resolve a strip selection, picked raster or inspector member.
    /// A blank assignment has no source that can receive a brush stroke.
    pub(crate) fn world_source(&self, arena: &Arena, id: EntityId) -> Option<EntityId> {
        let member = world::member(arena, id);
        // The folder is the placement target, but a native layer edit
        // belongs to the actual selected child, including a nested folder.
        if world::is_live_plane(arena, member) {
            return Some(id);
        }
        if !anim::is_animation_folder(arena, member) {
            return Some(member);
        }
        let doc = self.doc()?;
        if self.timeline_on
            && doc.playing.is_none()
            && let Some(cel) = self
                .displayed_lock(arena)
                .filter(|cel| anim::cel_folder(arena, *cel) == Some(member))
        {
            return Some(cel);
        }
        cels::held(arena, doc.picture, member, self.world_frame())
    }

    /// New and Duplicate Animation Cel also work from the camera inspector.
    pub(crate) fn world_cel_target(&self, arena: &Arena) -> Option<(EntityId, EntityId)> {
        let layer = self.layer()?;
        let target = if world::is_world(arena, layer) {
            self.extras
                .world
                .selected
                .filter(|&id| world::owner(arena, id) == Some(layer))
        } else {
            Some(layer)
        };
        let folder = target
            .map(|id| world::member(arena, id))
            .filter(|&id| anim::is_animation_folder(arena, id))?;
        Some((world::owner(arena, folder)?, folder))
    }

    pub(crate) fn world_cel_action(
        &mut self,
        cx: &mut AppletContext<'_>,
        camera: EntityId,
        member: EntityId,
        action: CelAction,
    ) {
        if self.gesture.is_some() || self.transform.is_some() || self.warp.is_some() {
            return;
        }
        let Some((picture, frame)) = self.doc().map(|d| (d.picture, self.world_frame())) else {
            return;
        };
        let arena = &cx.world.arena;
        let member = world::member(arena, member);
        if world::owner(arena, member) != Some(camera)
            || world::is_live_plane(arena, member)
            || sue_model::picture::picture_of(arena, member) != Some(picture)
        {
            return;
        }
        let (folder, frame) = match action {
            CelAction::Animate => {
                let (edit, folder, _) = match cels::convert(arena, picture, camera, member) {
                    Ok(converted) => converted,
                    Err(error) => return cx.fail(error),
                };
                if !Self::apply(cx, edit) {
                    return;
                }
                // A trimmed clip may be blank at the current playhead.
                // Find its drawing without extending the clip.
                let arena = &cx.world.arena;
                let frame = frame.min(anim::length(arena, picture) - 1);
                let frame = if cels::held(arena, picture, folder, frame).is_some() {
                    frame
                } else {
                    cels::step(arena, picture, folder, frame, true)
                        .or_else(|| cels::step(arena, picture, folder, frame, false))
                        .map_or(frame, |(_, frame)| frame)
                };
                (folder, frame)
            }
            CelAction::New | CelAction::Duplicate => {
                let result = if action == CelAction::Duplicate {
                    anim::cels::duplicate_cel(arena, picture, member, frame)
                } else {
                    cels::new_cel(arena, picture, camera, member, frame)
                };
                let (edit, _, frame) = match result {
                    Ok(added) => added,
                    Err(error) => return cx.fail(error),
                };
                if !Self::apply(cx, edit) {
                    return;
                }
                self.clean.insert(picture, u64::MAX);
                (member, frame)
            }
            CelAction::Previous | CelAction::Next => {
                let Some((_, frame)) =
                    cels::step(arena, picture, member, frame, action == CelAction::Next)
                else {
                    return;
                };
                (member, frame)
            }
            CelAction::Draw | CelAction::Flat => (member, frame),
        };
        let arena = &cx.world.arena;
        let Some(track) =
            anim::timeline(arena, picture).and_then(|sequence| anim::track_of(sequence, folder))
        else {
            return cx.fail(tr!("not-an-animation-folder"));
        };
        self.timeline_on = true;
        self.clear_cel_lock();
        self.cel_peek = None;
        self.anim_ui.selection = None;
        self.anim_ui.press = None;
        self.anim_ui.graph.set_open(false);
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
            doc.track = track;
            doc.frame = frame;
            doc.mask_edit = false;
        }
        if let Some(cel) = cels::held(arena, picture, folder, frame) {
            self.edit_source(arena, cel);
            if action != CelAction::Flat {
                if self.toolbox.tool() == Tool::Figure {
                    self.toolbox.pick(Tool::Pen);
                }
                self.extras.world.projected = Some(cel);
                self.prepare_world_input(arena);
            }
        } else {
            // A blank is not a request to modify the previous exposure.
            self.pick_layers(arena, &[folder], crate::select::Op::Replace);
            self.extras.world.selected = Some(folder);
            self.extras.world.projected = None;
            self.extras.world.ink_map = None;
            cx.notify(tr!("world-cel-empty-help"));
        }
        // Keep the docked timeline in sync. Opening its modal version
        // would cover the drawing the artist just chose to work on.
        if self.touch.handheld
            && !self.touch.can_dock_timing()
            && matches!(action, CelAction::Draw | CelAction::Flat)
            && self.layer() != Some(folder)
        {
            self.touch.fullscreen = false;
            self.sheet = None;
        } else {
            self.show_palette(crate::dock::Palette::Timeline);
        }
    }
}
