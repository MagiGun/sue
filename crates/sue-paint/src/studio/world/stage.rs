//! Work in camera pixels until the final inverse projection. A drag
//! only changes the view's draft. The member changes once, at release.

use super::{Gesture, Placement, SuePaint, Tool, world};
use crate::composite::FrameView;
use crate::panels::tool_property::world::Mode;
use crate::three::{self, View3D};
use egui::{Modifiers, Pos2, Rect};
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

#[derive(Debug)]
pub(crate) struct Arrange {
    pub(super) world: EntityId,
    pub(super) member: EntityId,
    pub(super) base: Placement,
    basis: world::PlacementFrame,
    pub(super) at: Placement,
    origin: Pos2,
    screen: Pos2,
    map: Option<crate::composite::SampleMap>,
    depth: f32,
    view: View3D,
    mode: Mode,
    frame: u32,
    movement: Option<sue_core::Time>,
}

impl SuePaint {
    pub(crate) fn stage_frame(&self, arena: &Arena) -> Option<FrameView> {
        let doc = self.doc()?;
        if self.timeline_on {
            let mut view = crate::anim::frame_view(arena, doc.picture, doc.frame, None, None)?;
            if doc.playing.is_none()
                && let Some(cel) = self.displayed_lock(arena)
            {
                crate::panels::timeline::show_target(arena, doc.picture, &mut view, cel);
            }
            if let Some((layer, sample)) = self.preview_figure(arena) {
                view.figures.retain(|(id, _)| *id != layer);
                view.figures.push((layer, sample));
            }
            Some(view)
        } else {
            None
        }
    }

    /// Also called for the offscreen guide. Both drawing and picking use
    /// the transform at the actual playhead, including a slider preview.
    pub(super) fn stage_map(
        &self,
        arena: &Arena,
        world: EntityId,
        member: EntityId,
    ) -> Option<world::render::Drawing> {
        let source = self.world_source(arena, member)?;
        let view = self.view3d_now(arena, world)?;
        // Reuse the frame already evaluated by playback. Recompute only
        // when a live gesture has moved ahead of the displayed draft.
        let (_, draft) = self.world_canvas_state(arena);
        if self.timeline_on
            && let Some(display) = self.doc()?.compositor.view()
            && display.world_place == draft
        {
            return world::render::drawing(arena, world, source, &view, Some(display));
        }
        let mut frame = self.stage_frame(arena);
        if let Some(placement) = draft {
            frame.get_or_insert_with(FrameView::default).world_place = Some(placement);
        }
        world::render::drawing(arena, world, source, &view, frame.as_ref())
    }

    pub(crate) fn prepare_world_input(&mut self, arena: &Arena) {
        let Some(member) = self.extras.world.projected else {
            return;
        };
        let Some(world) = world::owner(arena, member)
            .filter(|_| self.layer() == Some(member) && !world::is_live_plane(arena, member))
        else {
            self.extras.world.projected = None;
            self.extras.world.ink_map = None;
            return;
        };
        // Keep the stroke on the plane on which it began.
        if matches!(self.gesture, Some(Gesture::Engine(_))) {
            return;
        }
        // Never reuse another exposure's projection after a scrub or undo.
        if self.world_source(arena, member) != Some(member) {
            self.extras.world.ink_map = None;
            return;
        }
        self.extras.world.ink_map = self
            .stage_map(arena, world, member)
            .map(|map| (member, map));
    }

    pub(crate) fn projected_tool_blocked(
        &mut self,
        tool: Tool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let Some(id) = self
            .extras
            .world
            .projected
            .filter(|&id| self.layer() == Some(id))
        else {
            return false;
        };
        if matches!(tool, Tool::Hand | Tool::Zoom) {
            return false;
        }
        let blender =
            tool == Tool::Blend && crate::canvas::engine::is_blender(self.toolbox.current());
        if world::is_live_plane(&cx.world.arena, id)
            || (!tool.paints() && !blender)
            || tool == Tool::Figure
            || self
                .doc()
                .is_some_and(|d| d.mask_edit || d.quick_mask.is_some())
        {
            cx.notify(tr!("world-use-flat"));
            return true;
        }
        if !self
            .extras
            .world
            .ink_map
            .as_ref()
            .is_some_and(|(layer, _)| *layer == id)
            || !world::owner(&cx.world.arena, id)
                .is_some_and(|w| three::scene::editable(&cx.world.arena, w))
        {
            cx.notify(tr!("world-ink-outside"));
            return true;
        }
        // The mapping was prepared for the frame the artist touched.
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
        }
        false
    }

    pub(crate) fn world_stroke_active(&self) -> bool {
        self.extras.world.projected.is_some() && matches!(self.gesture, Some(Gesture::Engine(_)))
    }

    pub(crate) fn world_press(
        &mut self,
        point: Pos2,
        pos: Pos2,
        keys: Modifiers,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let arena = &cx.world.arena;
        let Some(doc) = self.doc() else { return false };
        let Some(id) = doc.layer.filter(|&l| world::is_world(arena, l)) else {
            return false;
        };
        if keys.any() || self.pose_controls.camera(id).is_some() || self.surface_tool.move_objects {
            return false;
        }
        if !three::scene::editable(arena, id) || doc.playing.is_some() {
            return true;
        }
        let Some(view) = self.view3d_now(arena, id) else {
            return true;
        };
        let frame = self.stage_frame(arena);
        let Some(hit) = world::render::pick(
            arena,
            doc.picture,
            id,
            &view,
            [point.x, point.y],
            frame.as_ref(),
            true,
        ) else {
            return false; // Empty space runs the usual orbit gesture.
        };
        let member = world::member(arena, hit.id);
        let Some(basis) = world::placement_frame(arena, id, member, frame.as_ref()) else {
            self.extras.world.selected = Some(member);
            cx.notify(tr!("world-parent-missing"));
            return true;
        };
        let at = basis.local;
        let map = frame.as_ref().and_then(|v| v.sample_map(arena, id));
        let frame = doc.frame;
        let mode = self.extras.world.mode;
        self.extras.world.selected = Some(member);
        if world::place(arena, id, member, &at).is_err() {
            cx.notify(tr!("world-lock-member"));
            return true;
        }
        if mode == Mode::Turn
            && !three::is_3d(arena, member)
            && world::faces_camera(arena, id, member)
        {
            cx.notify(tr!("world-use-fixed"));
            return true;
        }
        self.gesture = Some(Gesture::World(Box::new(Arrange {
            world: id,
            member,
            base: at,
            basis,
            at,
            origin: point,
            screen: pos,
            map,
            depth: hit.depth,
            view,
            mode,
            frame,
            movement: self.movement_time_3d(arena, member),
        })));
        true
    }

    pub(crate) fn world_drag(&mut self, pos: Pos2, viewport: Rect, size: [u32; 2]) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let Some(Gesture::World(drag)) = &mut self.gesture else {
            return;
        };
        let movement = pos - drag.screen;
        let mut at = drag.basis.displayed;
        if movement.length() > 2. {
            let local = |point: Pos2| {
                drag.map.as_ref().map_or(point, |map| {
                    let [x, y] = map.at([point.x, point.y]);
                    Pos2::new(x, y)
                })
            };
            let delta = local(doc.view.to_picture(viewport, size, pos)) - local(drag.origin);
            match drag.mode {
                Mode::Move => {
                    let Some(target) =
                        world::move_at_depth(&drag.view, size, at, [delta.x, delta.y], drag.depth)
                    else {
                        return;
                    };
                    at = target;
                }
                Mode::Depth => {
                    // Move parallel to the camera's sight line. Keep the
                    // grabbed point in front of the near plane.
                    let pitch = drag.view.pitch.to_radians();
                    let yaw = drag.view.yaw.to_radians();
                    let toward = [
                        pitch.cos() * yaw.sin(),
                        pitch.sin(),
                        pitch.cos() * yaw.cos(),
                    ];
                    let shift = (-movement.y * drag.depth / 300.).min(drag.depth - 0.08);
                    for (coordinate, axis) in at.position.iter_mut().zip(toward) {
                        *coordinate += axis * shift;
                    }
                }
                Mode::Turn => {
                    // Keep angles continuous across a half turn for animation.
                    at.turn[0] += movement.x * 0.5;
                    at.turn[1] += movement.y * 0.5;
                }
                Mode::Scale => {
                    let limits = Placement::SCALES;
                    let ratio = at.scale / drag.base.scale;
                    at.scale = (at.scale * (-movement.y / 160.).exp())
                        .clamp(*limits.start() * ratio, *limits.end() * ratio);
                }
            }
        }
        if let Some(local) = drag.basis.to_local(at) {
            drag.at = local;
        }
    }

    pub(crate) fn world_release(&mut self, cx: &mut AppletContext<'_>, drag: Arrange) {
        if drag.at != drag.base
            && self
                .doc()
                .is_some_and(|doc| doc.frame == drag.frame && doc.layer == Some(drag.world))
            && self.movement_time_3d(&cx.world.arena, drag.member) == drag.movement
            && self.world_at(&cx.world.arena, drag.member) == Some(drag.base)
        {
            self.place_world(cx, drag.world, drag.member, drag.at, false, false);
        }
    }
}
