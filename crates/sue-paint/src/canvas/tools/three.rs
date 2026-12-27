//! The Operation tool on 3D layers: a drag turns the camera (Shift moves
//! it, Ctrl comes nearer or goes further), and on a drawing figure a body
//! part bends at its joint (Shift twists it).

mod camera;
mod controls;
mod paint;
mod rig;

pub(crate) use controls::PoseControls;

use egui::Pos2;
use sue_wm::AppletContext;

use super::Press;
use crate::doc;
use crate::studio::{Gesture, SuePaint};

/// How a drawing figure is seen on its 3D layer.
pub(crate) struct FigureSight {
    /// Its model.
    pub(crate) model: sue_core::EntityId,
    /// Its pose.
    pub(crate) pose: crate::figure::Pose,
    /// Its body.
    pub(crate) body: crate::figure::Body,
    /// The layer's camera.
    pub(crate) lens: crate::three::Camera,
    /// Where the layer sits on the picture.
    pub(crate) offset: [f32; 2],
    /// Towards the camera, used to disambiguate overlapping parts.
    front: [f32; 3],
    /// The direction of the horizontal camera axis.
    right: [f32; 3],
    editable: bool,
}

impl SuePaint {
    /// The Operation tool pressed on a 3D layer.
    pub(super) fn three_press(&mut self, press: &Press, cx: &mut AppletContext<'_>) {
        let Press {
            pos,
            p,
            modifiers,
            size,
            ..
        } = *press;
        // A 3D layer: drag to turn the camera, Shift to move it,
        // Ctrl to come nearer or go further.
        let Some(layer) = self.layer() else {
            return;
        };
        if self.surface_tool.move_objects {
            let pixel = [p.x, p.y];
            let xy = pixel.map(|v| v.floor() as i64);
            let arena = &cx.world.arena;
            let candidates = self.layers_painted_in(
                arena,
                [xy, xy],
                crate::fill::Exclude {
                    locked: true,
                    ..Default::default()
                },
            );
            if let Some(grab) = crate::three::scene::Grab::at_time(
                arena,
                &candidates,
                pixel,
                self.timeline_time_3d(arena),
            ) && let Some(base) = self.view3d_now(arena, grab.layer())
            {
                let layer = grab.layer();
                self.pick_layers(arena, &[layer], crate::select::Op::Replace);
                self.figure_joint = None;
                self.gesture = Some(Gesture::Orbit {
                    layer,
                    start: pos,
                    base,
                    // A click only selects. Defer the raster copy to the first motion.
                    before: Vec::new(),
                    mode: 0,
                    grab: Some(Box::new(grab)),
                });
            }
            return;
        }
        if self.surface_tool.paint
            && self.surface_tool.model == crate::three::model_of(&cx.world.arena, layer)
        {
            let Some(info) = self.doc().and_then(|doc| {
                doc::layers(&cx.world.arena, doc.picture)
                    .into_iter()
                    .find(|info| info.id == layer)
            }) else {
                return;
            };
            if info.locked {
                cx.notify(tr!("model-paint-locked"));
                return;
            }
            let offset = info.style.offset.map(|v| v as f32);
            let point = crate::three::paint::Point {
                pos: [p.x - offset[0], p.y - offset[1]],
                pressure: self.pressure.unwrap_or(1.),
            };
            let brush = crate::three::paint::Brush {
                color: self.drawing_color(),
                erase: self.transparent || self.surface_tool.brush.erase,
                ..self.surface_tool.brush
            };
            if let Some(stroke) = crate::three::paint::Stroke::start_at(
                &cx.world.arena,
                layer,
                self.surface_tool.slot,
                brush,
                point,
                self.timeline_time_3d(&cx.world.arena),
            ) {
                self.gesture = Some(Gesture::Surface {
                    stroke: Box::new(stroke),
                    offset,
                });
            } else {
                cx.notify(tr!("model-paint-target"));
            }
            return;
        }
        if self
            .layer_info(&cx.world.arena)
            .is_some_and(|info| info.locked || !info.style.visible)
        {
            cx.notify(tr!("model-paint-locked"));
            return;
        }
        // In camera mode even a drag over a body goes to the camera.
        // In pose mode the background still orbits as before.
        let camera = self.pose_controls.camera(layer);
        if camera.is_none()
            && let Some(sight) = self.figure_sight(&cx.world.arena, layer)
            && let Some(rig) = self.project_rig(&sight, press.viewport, size, cx)
        {
            let local = [p.x - sight.offset[0], p.y - sight.offset[1]];
            let at = egui::pos2(local[0], local[1]);
            if let Some(hit) = rig.hit(at) {
                let (joint, how, like) = match hit {
                    rig::Hit::Part(joint) => {
                        // Keep overlapping parts available for deliberate cycling.
                        self.pose_controls.parts = Some((sight.model, rig.parts(at)));
                        let joints = sight.body.joints();
                        let placed = crate::figure::bones(&sight.pose, &sight.body);
                        let limb = crate::figure::limb_of(&sight.body, joint);
                        let root = joints[joint].parent.is_none();
                        let trunk =
                            sight.body.kind == crate::figure::Kind::Body && matches!(joint, 1 | 2);
                        let like = match limb {
                            Some(limb) => placed[limb[2]].0,
                            None if root => placed[joint].0,
                            None if trunk => placed[3].0,
                            None => placed[joint].1,
                        };
                        let how = if modifiers.shift {
                            1
                        } else if root && modifiers.command {
                            0
                        } else if root || modifiers.command {
                            // Move the whole figure from this part's
                            // depth, with the usual floor and pin rules.
                            9
                        } else if trunk {
                            10
                        } else {
                            2
                        };
                        (joint, how, like)
                    }
                    other => {
                        let Some(joint) = rig.chosen else { return };
                        let (how, mut like) = match other {
                            rig::Hit::Ring(axis, around) => (3 + axis as u8, around),
                            rig::Hit::Arrow(axis, start) => (6 + axis as u8, start),
                            rig::Hit::Tangent(axis, tangent) => (12 + axis as u8, tangent),
                            rig::Hit::Swivel => (11, [0.0; 3]),
                            rig::Hit::Part(_) => return,
                        };
                        // Both ring projections carry their signed angular gain
                        // in the last slot. Latch fine control on press so the
                        // joint stays put if Shift is released before the pen.
                        if modifiers.shift
                            && matches!(other, rig::Hit::Ring(..) | rig::Hit::Tangent(..))
                        {
                            like[2] *= 0.1;
                        }
                        (joint, how, like)
                    }
                };
                let stood = cx
                    .world
                    .arena
                    .get_by_id(sight.model)
                    .map_or([None; 3], |model| {
                        [
                            crate::three::OBJECT_X,
                            crate::three::OBJECT_Y,
                            crate::three::OBJECT_Z,
                        ]
                        .map(|key| {
                            model
                                .property(key)
                                .and_then(sue_core::Value::as_f64)
                                .map(|v| v as f32)
                        })
                    });
                let stood = if self.figure_time(&cx.world.arena, layer).is_some() {
                    sight.body.place.position.map(Some)
                } else {
                    stood
                };
                self.figure_joint = Some(joint);
                self.gesture = Some(Gesture::Pose {
                    layer,
                    joint,
                    start: pos,
                    base: sight.pose,
                    how,
                    stood,
                    grip: local,
                    like,
                    // A selection does not need a full-resolution pixel copy.
                    before: Vec::new(),
                });
                return;
            }
        }
        let mode = if modifiers.shift {
            1
        } else if modifiers.command {
            2
        } else {
            camera.unwrap_or(0)
        };
        self.start_camera_drag(layer, pos, mode, cx);
    }

    /// Before the first real motion only. Tapping a joint or the canvas
    /// and minor pen jitter neither create history nor copy the raster.
    fn begin_3d_motion(&mut self, pos: Pos2, cx: &AppletContext<'_>) -> bool {
        let timed = match &self.gesture {
            Some(Gesture::Orbit { layer, .. }) => {
                self.camera_time_3d(&cx.world.arena, *layer).is_some()
            }
            Some(Gesture::Pose { layer, .. }) => {
                self.figure_time(&cx.world.arena, *layer).is_some()
            }
            _ => false,
        };
        let (layer, start, before) = match &mut self.gesture {
            Some(
                Gesture::Pose {
                    layer,
                    start,
                    before,
                    ..
                }
                | Gesture::Orbit {
                    layer,
                    start,
                    before,
                    ..
                },
            ) => (*layer, *start, before),
            _ => return false,
        };
        if !before.is_empty()
            || (timed && (self.three_draft.is_some() || self.actor_draft.is_some()))
        {
            return true;
        }
        let threshold = if cx.view.form_factor == sue_platform::FormFactor::Desktop {
            1.5
        } else {
            3.0
        };
        if pos.distance(start) < threshold {
            return false;
        }
        if !timed {
            let Some(bytes) = doc::raster(&cx.world.arena, layer).and_then(|r| r.bytes()) else {
                return false;
            };
            before.extend_from_slice(bytes);
        }
        self.pose_controls.parts = None;
        true
    }

    fn project_rig(
        &self,
        sight: &FigureSight,
        viewport: egui::Rect,
        size: [u32; 2],
        cx: &AppletContext<'_>,
    ) -> Option<rig::Rig> {
        let view = self.doc()?.view;
        let bounds = [
            viewport.left_top(),
            viewport.right_top(),
            viewport.left_bottom(),
            viewport.right_bottom(),
        ]
        .map(|corner| view.to_picture(viewport, size, corner) - egui::Vec2::from(sight.offset));
        let touch = cx.view.form_factor != sue_platform::FormFactor::Desktop;
        Some(rig::Rig::new(
            sight,
            self.figure_joint,
            view.zoom,
            touch,
            egui::Rect::from_points(&bounds),
        ))
    }

    /// Continue a surface paint guide in the model layer's local pixels.
    pub(super) fn surface_drag(&mut self, pos: Pos2, viewport: egui::Rect, size: [u32; 2]) {
        let Some(p) = self
            .doc()
            .map(|doc| doc.view.to_picture(viewport, size, pos))
        else {
            return;
        };
        if let Some(Gesture::Surface { stroke, offset }) = self.gesture.as_mut() {
            stroke.push(crate::three::paint::Point {
                pos: [p.x - offset[0], p.y - offset[1]],
                pressure: self.pressure.unwrap_or(1.),
            });
        }
    }

    /// Apply both the material's texture and the rendered layer, or neither.
    pub(crate) fn finish_surface(
        &mut self,
        cx: &mut AppletContext<'_>,
        stroke: crate::three::paint::Stroke,
    ) {
        match stroke.finish(&cx.world.arena) {
            Ok(Some(edit)) => {
                Self::apply(cx, edit);
            }
            Ok(None) => cx.notify(tr!("model-paint-miss")),
            Err(error) => cx.fail(error),
        }
    }

    /// A drawing figure posed by a drag to `pos`: its picked part taken
    /// where the pointer goes (a hand or foot with its limb following,
    /// pinned hands and feet staying put), twisted, or turned about one
    /// axis by a ring of the rotation manipulator.
    pub(super) fn pose_drag(
        &mut self,
        pos: Pos2,
        viewport: egui::Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        if !self.begin_3d_motion(pos, cx) {
            return;
        }
        let Some(Gesture::Pose {
            layer,
            joint,
            start,
            base,
            how,
            stood,
            grip,
            like,
            ..
        }) = &self.gesture
        else {
            return;
        };
        let (layer, joint, how, grip, like) = (*layer, *joint, *how, *grip, *like);
        let stood = *stood;
        let (dx, dy) = (pos.x - start.x, pos.y - start.y);
        let base = base.clone();
        let mut pose = base.clone();
        if pose.0.len() <= joint {
            return;
        }
        let Some(sight) = self.figure_sight(&cx.world.arena, layer) else {
            return;
        };
        // The body as it stood when the drag began: the previews since
        // have moved it.
        let mut body = sight.body;
        body.place.position = stood.map(|value| value.unwrap_or(0.0));
        let keep = body.limits_enabled(self.figure_limits);
        let pinned: Vec<usize> = cx
            .world
            .arena
            .get_by_id(sight.model)
            .map(crate::figure::pins_of)
            .unwrap_or_default();
        let mut stands = None;
        let here = self
            .doc()
            .map(|doc| doc.view.to_picture(viewport, size, pos));
        let local = here.map(|p| [p.x - sight.offset[0], p.y - sight.offset[1]]);
        match (how, local) {
            (11, _) => {
                let Some(limb) = crate::figure::limb_of(&body, joint) else {
                    return;
                };
                pose = crate::figure::swiveled(&base, &body, limb, dx - dy * 0.5, keep);
            }
            (12..=14, Some(local)) => {
                let by =
                    ((local[0] - grip[0]) * like[0] + (local[1] - grip[1]) * like[1]) * like[2];
                let turn = crate::figure::turned(base.0[joint], usize::from(how - 12), by);
                pose.set_turn(&body, joint, turn, keep);
            }
            (1, _) => {
                let mut turn = base.0[joint];
                turn[1] += dx * 0.6;
                pose.set_turn(&body, joint, turn, keep);
            }
            (2, Some(local)) => {
                // Where the carried point is taken: as far across the
                // layer as the pointer went, as far from the camera as
                // it was.
                let Some(from) = sight.lens.project(like) else {
                    return;
                };
                let to = [from[0] + local[0] - grip[0], from[1] + local[1] - grip[1]];
                let target = sight.lens.unproject(to, like);
                pose = crate::figure::dragged(&base, &body, joint, target, keep);
            }
            (6..=9, Some(local)) => {
                // The whole body: along an arrow's axis as far as the
                // pointer went along the arrow, or where the pointer
                // takes the hips, as far from the camera as they were.
                let lens = crate::three::Camera::new(
                    &self.view3d_now(&cx.world.arena, layer).unwrap_or_default(),
                    self.figure_canvas(&cx.world.arena, layer),
                    body.frame(),
                );
                let Some(from) = lens.project(like) else {
                    return;
                };
                let by = [local[0] - grip[0], local[1] - grip[1]];
                let shift = if how == 9 {
                    let to = lens.unproject([from[0] + by[0], from[1] + by[1]], like);
                    [0, 1, 2].map(|axis| to[axis] - like[axis])
                } else {
                    let axis = usize::from(how - 6);
                    let mut ahead = like;
                    ahead[axis] += 1.0;
                    let Some(to) = lens.project(ahead) else {
                        return;
                    };
                    let along = [to[0] - from[0], to[1] - from[1]];
                    let long = along[0] * along[0] + along[1] * along[1];
                    let mut shift = [0.0; 3];
                    if long > 1e-6 {
                        shift[axis] = (by[0] * along[0] + by[1] * along[1]) / long;
                    }
                    shift
                };
                let (moved, position) = crate::figure::moved(&base, &body, shift, &pinned, keep);
                pose = moved;
                stands = Some(position);
            }
            (10, Some(local)) => {
                let Some(from) = sight.lens.project(like) else {
                    return;
                };
                let to = [from[0] + local[0] - grip[0], from[1] + local[1] - grip[1]];
                let target = sight.lens.unproject(to, like);
                pose = crate::figure::leaned(&base, &body, joint, target, keep);
            }
            (3..=5, Some(local)) => {
                let angle = |p: [f32; 2]| (p[1] - like[1]).atan2(p[0] - like[0]).to_degrees();
                let mut by = angle(local) - angle(grip);
                if by > 180.0 {
                    by -= 360.0;
                } else if by < -180.0 {
                    by += 360.0;
                }
                let turn = crate::figure::turned(base.0[joint], usize::from(how - 3), by * like[2]);
                pose.set_turn(&body, joint, turn, keep);
            }
            _ => {
                // The whole figure (its root): bent and swung.
                let behind = self
                    .view3d_now(&cx.world.arena, layer)
                    .is_some_and(|view| view.yaw.to_radians().cos() < 0.0);
                let side = if behind { -1.0 } else { 1.0 };
                let mut turn = base.0[joint];
                turn[0] = (base.0[joint][0] + dy * 0.5).clamp(-180.0, 180.0);
                turn[2] = (base.0[joint][2] + dx * 0.5 * side).clamp(-180.0, 180.0);
                pose.set_turn(&body, joint, turn, keep);
            }
        }
        // The dragged wrist or ankle can be repositioned or twisted
        // directly. Swivel keeps its own endpoint in place.
        let dragged = crate::figure::limb_of(&body, joint).map(|limb| limb[2]);
        let pins: Vec<usize> = pinned
            .into_iter()
            .filter(|pin| !(Some(*pin) == dragged && (how == 11 || *pin == joint)))
            .collect();
        // (Moving the whole body has held them already.)
        if !pins.is_empty() && stands.is_none() {
            pose = crate::figure::held(&pose, &base, &body, &pins, keep);
        }
        self.preview_pose(cx, layer, &pose, stands);
    }

    /// The size of 3D layer `layer`'s picture.
    fn figure_canvas(&self, arena: &sue_core::Arena, layer: sue_core::EntityId) -> [u32; 2] {
        doc::raster(arena, layer).map_or([1, 1], |raster| [raster.width(), raster.height()])
    }

    /// How the drawing figure of 3D layer `layer` is seen: its camera,
    /// where the layer sits on the picture, and its model, pose and body.
    pub(crate) fn figure_sight(
        &self,
        arena: &sue_core::Arena,
        layer: sue_core::EntityId,
    ) -> Option<FigureSight> {
        let model = crate::figure::of_layer(arena, layer)?;
        let entity = arena.get_by_id(model).ok()?;
        let sample = self.figure_now(arena, layer)?;
        let pose = sample.pose;
        let mut body = crate::figure::Body::of(entity);
        body.place = sample.place;
        let view = self.view3d_now(arena, layer)?;
        let raster = doc::raster(arena, layer)?;
        let lens =
            crate::three::Camera::new(&view, [raster.width(), raster.height()], body.frame());
        let info = self.doc().and_then(|doc| {
            doc::layers(arena, doc.picture)
                .into_iter()
                .find(|info| info.id == layer)
        });
        let editable = info
            .as_ref()
            .is_some_and(|info| info.style.visible && !info.locked);
        let offset = info.map_or([0.0; 2], |info| {
            [info.style.offset[0] as f32, info.style.offset[1] as f32]
        });
        let (yaw, pitch) = (view.yaw.to_radians(), view.pitch.to_radians());
        Some(FigureSight {
            editable,
            model,
            pose,
            body,
            lens,
            offset,
            front: [
                pitch.cos() * yaw.sin(),
                pitch.sin(),
                pitch.cos() * yaw.cos(),
            ],
            right: [yaw.cos(), 0.0, -yaw.sin()],
        })
    }

    /// The 3D camera turned, moved or brought nearer by a drag to `pos`.
    pub(super) fn orbit_drag(
        &mut self,
        pos: Pos2,
        viewport: egui::Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let Some(Gesture::Orbit {
            layer,
            start,
            base,
            mode,
            grab,
            ..
        }) = &self.gesture
        else {
            return;
        };
        if let Some(grab) = grab.as_deref().copied() {
            if let Some(p) = self
                .doc()
                .map(|doc| doc.view.to_picture(viewport, size, pos))
            {
                self.preview_object_move(cx, grab, [p.x, p.y]);
            }
            return;
        }
        let (layer, start, base, mode) = (*layer, *start, *base, *mode);
        if !self.begin_3d_motion(pos, cx) {
            return;
        }
        let view = camera::moved(base, mode, pos - start);
        self.preview_view3d(cx, layer, &view);
    }
}
