//! 3D layers, drawing figures and their poses, and lines and tones
//! from 3D.

pub(crate) mod actor;

use std::path::Path;

use sue_core::txn::{ReplaceComponent, SetProperty};
use sue_core::{Arena, EntityId, Time, Value};
use sue_model::picture;
use sue_wm::AppletContext;

use super::{SuePaint, later};
use crate::anim::motion;
use crate::doc;
use crate::filters::Filter;
use crate::three::{View3D, scene::Match};

/// The selected material follows its model only. Switching models resets
/// selection without touching the document or recording an undo step.
#[derive(Default)]
pub(crate) struct SurfaceTool {
    pub(crate) model: Option<EntityId>,
    pub(crate) slot: usize,
    pub(crate) paint: bool,
    pub(crate) move_objects: bool,
    pub(crate) brush: crate::three::paint::Brush,
}

impl SurfaceTool {
    pub(crate) fn target(&mut self, id: EntityId, count: usize) {
        if self.model != Some(id) || self.slot >= count {
            self.model = Some(id);
            self.slot = 0;
            self.paint = false;
        }
    }
}

/// The side a joint's name says it is on.
fn side_of(joint: &str) -> Option<crate::figure::Side> {
    use crate::figure::Side;
    if joint.starts_with("Left") {
        Some(Side::Left)
    } else if joint.starts_with("Right") {
        Some(Side::Right)
    } else {
        None
    }
}

impl SuePaint {
    /// Keeps the pose of the figure, hand or head on the current 3D layer
    /// as a pose material, to use again (Clip Studio Paint's Register
    /// pose as material).
    pub(crate) fn register_pose(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(folder), Some(layer)) = (crate::materials::location(cx), self.layer()) else {
            return;
        };
        let Some(model) = crate::figure::of_layer(&cx.world.arena, layer)
            .and_then(|model| cx.world.arena.get_by_id(model).ok())
        else {
            cx.notify(tr!("pick-a-drawing-figure-layer"));
            return;
        };
        let Some(sample) = self.figure_now(&cx.world.arena, layer) else {
            return;
        };
        let pose = sample.pose;
        let mut body = crate::figure::Body::of(model);
        body.place = sample.place;
        // The next free name for this kind.
        let taken: Vec<String> = crate::materials::library(Some(&folder))
            .into_iter()
            .filter(|material| material.kind == crate::materials::POSE)
            .map(|material| material.name)
            .collect();
        let name = (1..)
            .map(|number| {
                let kind = match body.kind {
                    crate::figure::Kind::Body => tr!("figure-kind-body"),
                    crate::figure::Kind::Hand => tr!("figure-kind-hand"),
                    crate::figure::Kind::Head => tr!("figure-kind-head"),
                    crate::figure::Kind::Imported => tr!("figure-kind-model"),
                };
                tr!("pose-material-name", kind = kind, number = number)
            })
            .find(|name| !taken.contains(name))
            .unwrap_or_default();
        match crate::materials::register_figure_pose(&folder, &name, &body, &pose) {
            Ok(_) => {
                cx.notify(tr!("is-in-the-material-palette", name = name));
                self.show_material(crate::materials::POSE, name);
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Puts pose material `material` on the current figure, hand or head
    /// when it is of the pose's kind, else on a new one of that kind.
    pub(super) fn apply_pose_material(
        &mut self,
        cx: &mut AppletContext<'_>,
        material: &crate::materials::Material,
    ) {
        if material.kind == crate::materials::BODY {
            self.apply_body_material(cx, material);
            return;
        }
        let Some(source) = crate::materials::pose_material(material) else {
            cx.fail(tr!("cannot-read-the-material", name = material.name));
            return;
        };
        if let Some(layer) = self.layer()
            && let Some(next) = self.fitted_material_pose(&cx.world.arena, layer, &source, None)
        {
            if !crate::three::scene::editable(&cx.world.arena, layer) {
                cx.notify(tr!("pose-lib-target"));
                return;
            }
            if let Some(edit) = self.pose_edit(&cx.world.arena, layer, &next, &material.name) {
                Self::apply(cx, edit);
            }
            return;
        }
        if source.kind == crate::figure::Kind::Imported {
            cx.notify(tr!("pose-imported-rig-required"));
            return;
        }
        let model = crate::figure::new_of(&material.name, source.kind)
            .with_property(crate::figure::POSE, Value::from(source.pose.to_text()));
        self.add_3d_layer(cx, &material.name, model);
    }

    /// The hand of the drawing figure on `layer` at pixel `at` of that
    /// layer: the nearer one, when `at` is on it or `reach` beside it.
    pub(crate) fn hand_under(
        &self,
        arena: &sue_core::Arena,
        layer: EntityId,
        at: [f32; 2],
        reach: f32,
    ) -> Option<crate::figure::Side> {
        use crate::figure::{Kind, PosePart, Side, pose_part, solve};
        let sight = self.figure_sight(arena, layer)?;
        if sight.body.kind != Kind::Body {
            return None;
        }
        let joints = solve(&sight.pose, &sight.body);
        let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        [Side::Left, Side::Right]
            .into_iter()
            .filter_map(|side| {
                // The wrist first, then every finger from palm to tip.
                let hand: Vec<[f32; 2]> = joints
                    .iter()
                    .enumerate()
                    .filter(|(joint, _)| {
                        pose_part(&sight.body, *joint) == Some(PosePart::Hand(side))
                    })
                    .filter_map(|(_, (place, _))| sight.lens.project(*place))
                    .collect();
                let wrist = *hand.first()?;
                let long = hand.iter().map(|p| apart(*p, wrist)).fold(0.0, f32::max);
                let near = hand.iter().map(|p| apart(*p, at)).fold(f32::MAX, f32::min);
                // A finger's tip and the palm's edge lie past its joints.
                (near <= reach.max(long * 0.4)).then_some((side, near))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(side, _)| side)
    }

    /// Both a material drop and its preview fit the same pose, including
    /// VRM joint limits. A hand pose goes to `hand` of a body, else to the
    /// hand of the side picked on it, else to both.
    pub(crate) fn fitted_material_pose(
        &self,
        arena: &sue_core::Arena,
        layer: EntityId,
        source: &crate::materials::PoseMaterial,
        hand: Option<crate::figure::Side>,
    ) -> Option<crate::figure::Pose> {
        use crate::figure::{Body, Kind, Side};
        let entity = arena
            .get_by_id(crate::figure::of_layer(arena, layer)?)
            .ok()?;
        let sample = self.figure_now(arena, layer)?;
        let mut body = Body::of(entity);
        body.place = sample.place;
        let (kind, pose) = (source.kind, &source.pose);
        if kind == Kind::Imported {
            return source.fits_imported(&body).then(|| pose.clone());
        }
        let now = sample.pose;
        if body.kind == kind {
            return Some(pose.clone());
        }
        if body.kind == Kind::Imported
            && kind == Kind::Body
            && crate::model3d::is_vrm_humanoid(body.rig)
        {
            let pins = crate::figure::pins_of(entity);
            return crate::figure::applied_part(
                &now,
                &body,
                pose,
                kind,
                crate::figure::PosePart::All,
                &pins,
                body.limits,
            );
        }
        if kind == Kind::Hand && body.kind == Kind::Body {
            let picked = hand.or_else(|| {
                let joint = self.figure_joint.filter(|_| self.layer() == Some(layer))?;
                side_of(body.joints().get(joint)?.name)
            });
            let mut next = now;
            for side in [Side::Left, Side::Right] {
                if picked.is_none_or(|picked| picked == side) {
                    crate::figure::hand_onto_body(&body, &mut next, side, pose);
                }
            }
            return Some(next);
        }
        let from = Body {
            kind,
            ..Body::default()
        }
        .joints();
        crate::figure::retargeted(pose, &from, &body.joints(), &now)
    }

    /// Shapes the current drawing figure as body shape material
    /// `material`, as one step, else makes a new figure of that shape.
    fn apply_body_material(
        &mut self,
        cx: &mut AppletContext<'_>,
        material: &crate::materials::Material,
    ) {
        let Some(shaped) = crate::materials::body_of(material) else {
            cx.fail(tr!("cannot-read-the-material", name = material.name));
            return;
        };
        let current = self.layer().filter(|layer| {
            crate::figure::of_layer(&cx.world.arena, *layer)
                .and_then(|model| cx.world.arena.get_by_id(model).ok())
                .is_some_and(|model| {
                    crate::figure::Body::of(model).kind == crate::figure::Kind::Body
                })
        });
        if current.is_some() {
            self.shape_figure(cx, &material.name, |now| {
                now.with_shape_text(&shaped.shape_text())
            });
            return;
        }
        let model = crate::figure::new_model(&material.name);
        let model = body_values(&shaped)
            .into_iter()
            .fold(model, |model, (key, value)| model.with_property(key, value));
        self.add_3d_layer(cx, &material.name, model);
    }

    /// Keeps the body shape of the figure on the current 3D layer as a body
    /// shape material, to use again (Clip Studio Paint's Register body
    /// shape as material).
    pub(crate) fn register_body_shape(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(folder), Some(layer)) = (crate::materials::location(cx), self.layer()) else {
            return;
        };
        let Some(body) = crate::figure::of_layer(&cx.world.arena, layer)
            .and_then(|model| cx.world.arena.get_by_id(model).ok())
            .map(crate::figure::Body::of)
            .filter(|body| body.kind == crate::figure::Kind::Body)
        else {
            cx.notify(tr!("pick-a-drawing-figure-layer"));
            return;
        };
        let taken: Vec<String> = crate::materials::library(Some(&folder))
            .into_iter()
            .filter(|material| material.kind == crate::materials::BODY)
            .map(|material| material.name)
            .collect();
        let name = (1..)
            .map(|number| tr!("body-shape-material-name", number = number))
            .find(|name| !taken.contains(name))
            .unwrap_or_default();
        match crate::materials::register_body(&folder, &name, &body) {
            Ok(_) => {
                cx.notify(tr!("is-in-the-material-palette", name = name));
                self.show_material(crate::materials::BODY, name);
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Opens the Material palette on kind `kind` with `name` picked.
    fn show_material(&mut self, kind: &str, name: String) {
        self.panels.color_set = true;
        self.set_tab = 2;
        self.material_kind = self
            .material_kinds
            .iter()
            .position(|known| known.id == kind)
            .map_or(0, |index| index as u8 + 1);
        self.hub.materials_changed();
        self.material_pick = Some(name);
    }

    /// Adds a 3D layer showing `model` (a new model entity) above the
    /// current layer, as one step.
    pub(crate) fn add_3d_layer(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        model: sue_core::Entity,
    ) -> bool {
        let Some(picture) = self.picture() else {
            return false;
        };
        let (below, name) = (self.layer(), name.to_owned());
        let label = tr!("new-3d-layer-2", name = name.as_str());
        let steps = cx.history.depth();
        let long = later::takes_long(later::picture_pixels(&cx.world.arena, picture));
        self.later(cx, &label, long, move |arena, _| {
            let (edit, id) = crate::three::new_layer(arena, picture, below, &name, model.clone())?;
            Ok(Box::new(move |paint, cx| {
                if !Self::apply(cx, edit) {
                    return;
                }
                paint.pick_layers(&cx.world.arena, &[id], crate::select::Op::Replace);
                paint.figure_joint = None;
                paint.toolbox.pick(crate::tools::Tool::Operation);
                paint.toolbox.pick_sub(crate::tools::Tool::Operation, 0);
            }))
        });
        self.has_later() || cx.history.depth() != steps
    }

    /// Imports the model at `path` (glTF, GLB, OBJ, VRM or static FBX) as a 3D layer: the
    /// file is kept inside the model, so the picture needs nothing
    /// beside it, and kept among the 3D object materials to use again.
    pub(super) fn import_3d(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        self.import_3d_at(cx, path, None);
    }

    pub(super) fn import_3d_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        at: Option<super::files::Landing>,
    ) {
        if let Some(dir) = path.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
        let name = path
            .file_stem()
            .map_or_else(|| tr!("model"), |stem| stem.to_string_lossy().into_owned());
        match crate::materials::model_with_source(path) {
            Ok((model, source)) => {
                let id = model.id();
                match self.place_model(cx, &name, model, at) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(error) => {
                        cx.fail(error);
                        return;
                    }
                }
                if let Some(folder) = crate::materials::location(cx)
                    && let Ok(imported) = cx.world.arena.get_by_id(id)
                {
                    match crate::materials::register_imported_model(&folder, source, imported) {
                        Ok(_) => self.hub.materials_changed(),
                        Err(error) => cx.fail(tr!(
                            "model-registration-failed",
                            name = name,
                            error = crate::why(&error)
                        )),
                    }
                }
            }
            Err(error) => cx.fail(tr!(
                "cannot-import",
                name = name,
                error = crate::why(&error)
            )),
        }
    }

    /// Makes the figure on the current layer another of Sue's models,
    /// as one step.
    pub(crate) fn set_figure_model(
        &mut self,
        cx: &mut AppletContext<'_>,
        kind: crate::figure::Kind,
        build: crate::figure::Build,
        side: crate::figure::Side,
    ) {
        let Some(layer) = self.layer() else {
            return;
        };
        if let Some(edit) = crate::figure::set_model(
            &cx.world.arena,
            layer,
            kind,
            build,
            side,
            &tr!("change-model"),
        ) {
            self.figure_joint = None;
            Self::apply(cx, edit);
        } else {
            cx.notify(tr!("pick-a-drawing-figure-layer"));
        }
    }

    /// Pins or frees the picked hand or foot of the figure on the current
    /// layer (the end of the limb the picked joint belongs to), as one
    /// step: a pinned hand or foot stays where it is while the rest of
    /// the body is posed.
    pub(crate) fn toggle_pin(&mut self, cx: &mut AppletContext<'_>) {
        let Some((model, end)) = self.layer().and_then(|layer| {
            let model = crate::figure::of_layer(&cx.world.arena, layer)?;
            let body = crate::figure::Body::of(cx.world.arena.get_by_id(model).ok()?);
            let limb = crate::figure::limb_of(&body, self.figure_joint?)?;
            Some((model, limb[2]))
        }) else {
            cx.notify(tr!("pick-a-hand-or-foot-to-pin"));
            return;
        };
        let mut pins = cx
            .world
            .arena
            .get_by_id(model)
            .map(crate::figure::pins_of)
            .unwrap_or_default();
        match pins.iter().position(|pin| *pin == end) {
            Some(at) => {
                pins.remove(at);
            }
            None => pins.push(end),
        }
        let edit = doc::Edit::new(tr!("pin-joint")).then(SetProperty::new(
            model,
            crate::figure::PINS,
            crate::figure::pins_text(&pins),
        ));
        Self::apply(cx, edit);
    }

    /// A disabled timeline edits the static layer even if it has saved keys.
    pub(crate) fn timeline_time_3d(&self, arena: &Arena) -> Option<Time> {
        if !self.timeline_on {
            return None;
        }
        let doc = self.doc()?;
        let sequence = crate::anim::timeline(arena, doc.picture)?;
        Some(Time::from_frames(i64::from(doc.frame), sequence.rate))
    }

    pub(crate) fn camera_time_3d(&self, arena: &Arena, layer: EntityId) -> Option<Time> {
        self.timeline_time_3d(arena)
            .filter(|_| arena.get_by_id(layer).is_ok_and(motion::keyframes_on))
    }

    /// Lighting belongs to a selected model even in the World camera view.
    pub(crate) fn light_target(&self, arena: &Arena) -> Option<EntityId> {
        let layer = self.layer()?;
        let id = if crate::three::world::is_world(arena, layer) {
            self.extras
                .world
                .selected
                .filter(|&id| crate::three::world::owner(arena, id) == Some(layer))?
        } else {
            layer
        };
        crate::three::model_of(arena, id).map(|_| id)
    }

    /// The lens and light shared by the controls, projection and live previews.
    /// During a keyed drag the new view exists only in the draft.
    pub(crate) fn view3d_now(&self, arena: &Arena, layer: EntityId) -> Option<View3D> {
        if let Some(draft) = &self.three_draft
            && draft.layer == layer
            && draft.lighting_current(self, arena)
            && let Some((_, view)) = draft.camera
        {
            return Some(view);
        }
        self.timeline_time_3d(arena)
            .and_then(|time| motion::light::view_at(arena, layer, time))
            .or_else(|| arena.get_by_id(layer).ok().map(View3D::of))
    }

    /// The compositor can show a timed drag directly, without borrowing
    /// the layer's pixels or compositing a second, older camera over it.
    pub(crate) fn preview_camera_3d(&self, arena: &Arena) -> Option<(EntityId, View3D)> {
        let draft = self.three_draft.as_ref()?;
        if !draft.lighting_current(self, arena) {
            return None;
        }
        let (_, view) = draft.camera?;
        let tile = doc::raster(arena, draft.layer)?;
        Some((
            draft.layer,
            crate::three::Quick::view(&view, [tile.width(), tile.height()]),
        ))
    }

    /// Shows 3D layer `layer` as `view` sees it, in place, with the object
    /// placement and body shape Tool Property asked for this frame (while
    /// it is being changed; [`Self::finish_view3d`] records it). The first
    /// change of a drag keeps the layer and its model as they were.
    pub(crate) fn preview_view3d(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        view: &crate::three::View3D,
    ) {
        let Some(raster) = doc::raster(&cx.world.arena, layer) else {
            return;
        };
        let size = [raster.width(), raster.height()];
        let place = self.pending_place.take().filter(|(id, _)| *id == layer);
        if let Some((_, next)) = place
            && self.edit_actor_draft(&cx.world.arena, layer, |sample| sample.place = next)
        {
            return;
        }
        self.begin_draft(&cx.world.arena, layer);
        let model = crate::three::model_of(&cx.world.arena, layer);
        let shape = self.pending_shape.take().filter(|(id, _)| *id == layer);
        let look = self.pending_look.take().filter(|(id, _)| *id == layer);
        if (place.is_some() || shape.is_some() || look.is_some())
            && let Some(model) = model
            && let Ok(entity) = cx.world.arena.get_by_id_mut(model)
        {
            let properties = entity.properties_mut();
            if let Some((_, place)) = place {
                for (key, value) in place.values() {
                    properties.set(key, value);
                }
            }
            if let Some((_, body)) = shape {
                for (key, value) in body_values(&body) {
                    properties.set(key, value);
                }
            }
            if let Some((_, look)) = look {
                for (key, value) in look {
                    properties.set(key, value);
                }
            }
        }
        if let Some(draft) = self.three_draft.as_mut()
            && let Some((_, shown)) = draft.camera.as_mut()
        {
            *shown = *view;
            draft.shown = shown_now(&cx.world.arena, layer, draft.model);
            return;
        }
        if let Ok(entity) = cx.world.arena.get_by_id_mut(layer) {
            let properties = entity.properties_mut();
            for (key, value) in view.values() {
                properties.set(key, value);
            }
        }
        if let Some(draft) = self.three_draft.as_mut() {
            draft.shown = shown_now(&cx.world.arena, layer, draft.model);
        }
        if !crate::three::world::is_world(&cx.world.arena, layer) {
            self.show_quick(cx, layer, view, size);
        }
    }

    /// Preview a grabbed object with the camera fixed. Only the affected
    /// coordinates change. Returning to the press restores absent values.
    pub(crate) fn preview_object_move(
        &mut self,
        cx: &mut AppletContext<'_>,
        grab: crate::three::scene::Grab,
        pixel: [f32; 2],
    ) {
        let (layer, model) = (grab.layer(), grab.model());
        let arena = &cx.world.arena;
        let position = grab.moved(pixel).position;
        let original = grab.original().position;
        if (position == original && self.three_draft.is_none() && self.actor_draft.is_none())
            || !crate::three::scene::editable(arena, layer)
            || crate::three::model_of(arena, layer) != Some(model)
        {
            return;
        }
        if self.edit_actor_draft(arena, layer, |sample| sample.place.position = position) {
            return;
        }
        let (Some(raster), Some(view)) = (doc::raster(arena, layer), self.view3d_now(arena, layer))
        else {
            return;
        };
        let size = [raster.width(), raster.height()];
        self.begin_draft(arena, layer);
        let before = cx
            .world
            .arena
            .get_by_id(model)
            .map(sue_core::Entity::revision);
        let (Some(draft), Ok(entity)) = (
            self.three_draft.as_mut(),
            cx.world.arena.get_by_id_mut(model),
        ) else {
            return;
        };
        for (i, key) in [
            crate::three::OBJECT_X,
            crate::three::OBJECT_Y,
            crate::three::OBJECT_Z,
        ]
        .into_iter()
        .enumerate()
        {
            if position[i] != original[i] {
                entity.properties_mut().set(key, f64::from(position[i]));
            } else if let Some((_, Some(value))) = draft.model_props.iter().find(|(k, _)| *k == key)
            {
                entity.properties_mut().set(key, value.clone());
            } else {
                entity.properties_mut().remove(key);
            }
        }
        if let (Ok(entity), Ok(before)) = (cx.world.arena.get_by_id(model), before) {
            self.held_3d.moved(entity, before);
        }
        draft.shown = shown_now(&cx.world.arena, layer, Some(model));
        if draft.camera.is_none() {
            self.show_quick(cx, layer, &view, size);
        }
    }

    /// Draws 3D layer `layer` as `view` sees it quickly, into its pixels,
    /// while something on it is dragged (finely when it is let go): on a
    /// big canvas smaller, brought up smoothly (`three::Quick`). Only
    /// where the last preview drew and where this one draws is written,
    /// and only the rectangle that changed is composited again (the
    /// figure where it was and where it is), not the whole picture.
    fn show_quick(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        view: &crate::three::View3D,
        size: [u32; 2],
    ) {
        if self.show_on_gpu(cx, layer, view, size) {
            return;
        }
        let quick = crate::three::Quick::view(view, size);
        let arena = &cx.world.arena;
        let buffers = crate::three::model_of(arena, layer)
            .and_then(|model| arena.get_by_id(model).ok())
            .and_then(|model| {
                let place = crate::three::Placement::of(model);
                self.held_3d.render(arena, model, &quick, size, &place)
            });
        let Some(drawn) =
            buffers.and_then(|buffers| crate::three::Quick::draw(&buffers, &quick, size))
        else {
            return;
        };
        let shown = self
            .quick_shown
            .filter(|(id, _)| *id == layer)
            .map(|(_, rect)| rect);
        let Some(into) =
            doc::raster_mut(&mut cx.world.arena, layer).and_then(sue_core::RasterTile2D::bytes_mut)
        else {
            return;
        };
        let changed = drawn.put(into, shown);
        self.quick_shown = Some((layer, drawn.rect()));
        if let (Some(changed), Some(doc)) = (changed, self.doc_mut()) {
            doc.compositor
                .refresh_rects(&cx.world.arena, &[changed], Some(layer));
        }
    }

    /// Shows 3D layer `layer` as `view` sees it drawn on the GPU at the
    /// canvas's full size, in place of its pixels (which stay as they
    /// are), when the GPU shows the picture; `true` when the last frame
    /// already showed it so, and the quick drawing is not needed. Until
    /// then (the GPU's program being made, the first frame of a drag) the
    /// quick drawing goes on as well.
    fn show_on_gpu(
        &mut self,
        cx: &AppletContext<'_>,
        layer: EntityId,
        view: &crate::three::View3D,
        size: [u32; 2],
    ) -> bool {
        let Some(key) = self.doc().map(|doc| doc.gpu_key) else {
            return false;
        };
        if !self.gpu.shows_key(key) {
            return false;
        }
        let arena = &cx.world.arena;
        let Some(model) =
            crate::three::model_of(arena, layer).and_then(|model| arena.get_by_id(model).ok())
        else {
            return false;
        };
        // The GPU preview samples at vertices. A painted surface needs
        // its texture sampled per pixel during a pose or camera drag.
        if crate::three::paint::has_paint(arena, model.id()) {
            return false;
        }
        let place = crate::three::Placement::of(model);
        let Some(mesh) = (self.held_3d).layer_mesh(layer, model, view, size, &place) else {
            return false;
        };
        self.gpu_preview = Some(layer);
        self.gpu.preview(key, std::sync::Arc::new(mesh))
    }

    /// Ends the GPU's preview of a drag: every layer shows its own
    /// pixels again from the next frame on.
    fn end_gpu_preview(&mut self) {
        self.held_3d = crate::three::gpu::Kept::default();
        if self.gpu_preview.take().is_some() {
            self.gpu.end_previews();
        }
    }

    /// Keeps 3D layer `layer` and its model as they are now, before a drag
    /// changes them in place, unless a drag of the same layer already did.
    ///
    /// A draft left by a drag that never ended (a gesture taken away, a
    /// second finger) is dropped when anything has changed the layer or
    /// its model since that drag last showed them (an undo, a command),
    /// so a drag never records against a state that is gone.
    fn begin_draft(&mut self, arena: &sue_core::Arena, layer: EntityId) {
        let model = crate::three::model_of(arena, layer);
        if self.three_draft.as_ref().is_some_and(|draft| {
            draft.layer == layer
                && draft.model == model
                && draft.shown == shown_now(arena, layer, model)
        }) {
            return;
        }
        // The canvas gesture or panel control already owns the original
        // raster. Only a draft restarted after an outside change needs
        // another set of pixels. That case must restore the new state.
        let held = match &self.gesture {
            Some(super::Gesture::Orbit {
                layer: id, before, ..
            }) if *id == layer => Some(before),
            _ => self
                .view3d_before
                .as_ref()
                .filter(|(id, _, _)| *id == layer)
                .map(|(_, _, before)| before),
        };
        let camera = self
            .camera_time_3d(arena, layer)
            .and_then(|time| Some((time, motion::light::view_at(arena, layer, time)?)));
        let pixels = doc::raster(arena, layer)
            .filter(|_| camera.is_none() && !crate::three::world::is_world(arena, layer))
            .and_then(|raster| raster.bytes())
            .filter(|bytes| {
                self.three_draft.is_some() || held.is_none_or(|before| before.len() != bytes.len())
            })
            .map(<[u8]>::to_vec);
        self.three_draft = Some(Draft3d {
            layer,
            model,
            camera,
            light_revision: camera.and_then(|_| {
                let entity = arena.get_by_id(layer).ok()?;
                motion::light::active(entity).then(|| entity.revision())
            }),
            layer_props: snapshot(arena, layer, &view_keys()),
            model_props: model
                .map(|model| snapshot(arena, model, &MODEL_KEYS))
                .unwrap_or_default(),
            pixels,
            shown: shown_now(arena, layer, model),
        });
    }

    /// Shows the drawing figure of 3D layer `layer` posed as `pose`
    /// (and, when its whole body is being moved, standing at `stands`),
    /// in place (while it is being posed; [`Self::finish_pose`] records
    /// it).
    pub(crate) fn preview_pose(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        pose: &crate::figure::Pose,
        stands: Option<[f32; 3]>,
    ) {
        if self.edit_actor_draft(&cx.world.arena, layer, |sample| {
            sample.pose = pose.clone();
            if let Some(position) = stands {
                sample.place.position = position;
            }
        }) {
            return;
        }
        let Some(model) = crate::figure::of_layer(&cx.world.arena, layer) else {
            return;
        };
        if let Ok(entity) = cx.world.arena.get_by_id_mut(model) {
            entity
                .properties_mut()
                .set(crate::figure::POSE, pose.to_text());
            if let Some(stands) = stands {
                stand_at(entity, stands);
            }
        }
        let Some(raster) = doc::raster(&cx.world.arena, layer) else {
            return;
        };
        let size = [raster.width(), raster.height()];
        let Some(view) = self.view3d_now(&cx.world.arena, layer) else {
            return;
        };
        self.show_quick(cx, layer, &view, size);
    }

    /// Records a figure's pose change as one step: back to `base` and
    /// `before` (its pixels) and, when its whole body was moved, to
    /// where it `stood`, then the new pose and place.
    pub(crate) fn finish_pose(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        base: &crate::figure::Pose,
        before: Vec<u8>,
        stood: Option<[Option<f32>; 3]>,
    ) {
        if self.finish_actor_draft(cx, layer) || before.is_empty() {
            return;
        }
        let Some(model) = crate::figure::of_layer(&cx.world.arena, layer) else {
            return;
        };
        let Some(now) = cx
            .world
            .arena
            .get_by_id(model)
            .ok()
            .map(crate::figure::Pose::of)
        else {
            return;
        };
        let stands = cx
            .world
            .arena
            .get_by_id(model)
            .ok()
            .map(|entity| crate::three::Placement::of(entity).position);
        // Where it was moved to, when it was moved at all.
        let went = stood
            .zip(stands)
            .filter(|(stood, stands)| stood.map(|value| value.unwrap_or(0.0)) != *stands)
            .map(|(_, stands)| stands);
        if now == *base && went.is_none() {
            // Nothing to keep: the pixels from before the drag, not its
            // preview.
            self.end_quick_view();
            self.put_back_pixels(cx, layer, &before);
            return;
        }
        let label = if went.is_some() {
            tr!("figure-move")
        } else {
            tr!("pose")
        };
        // The preview stays until it is drawn finely; then everything is
        // back as it was, and the pose is one step.
        let base = base.to_text();
        let back: later::Done = Box::new(move |paint, cx| {
            paint.end_quick_view();
            if let Ok(entity) = cx.world.arena.get_by_id_mut(model) {
                entity.properties_mut().set(crate::figure::POSE, base);
                if let (Some(stood), Some(_)) = (stood, went) {
                    stand_back(entity, stood);
                }
            }
            paint.put_back_pixels(cx, layer, &before);
        });
        let long = later::takes_long(raster_pixels(&cx.world.arena, layer));
        let named = label.clone();
        self.later_after(cx, &label, long, Some(back), move |arena, _| {
            let edit = match went {
                Some(stands) => crate::figure::set_pose_placed(arena, layer, &now, stands, &named),
                None => crate::figure::set_pose(arena, layer, &now, &named),
            };
            Ok(Box::new(move |_, cx| {
                if let Some(edit) = edit {
                    Self::apply(cx, edit);
                }
            }))
        });
    }

    /// What a drag of a 3D layer showed quickly shows no more.
    fn end_quick_view(&mut self) {
        self.quick_shown = None;
        self.end_gpu_preview();
    }

    /// Records a drag of a 3D layer's camera, its object's placement or a
    /// figure's body shape as one step: everything back as it was before
    /// the drag (exactly, properties it did not have included), then the
    /// properties that changed and the layer drawn anew. `base` and
    /// `before` are the view and pixels the drag began from.
    pub(crate) fn finish_view3d(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        base: crate::three::View3D,
        before: Vec<u8>,
    ) {
        if self.finish_actor_draft(cx, layer) {
            return;
        }
        let Some(draft) = self.three_draft.take().filter(|draft| draft.layer == layer) else {
            self.end_quick_view();
            if !before.is_empty() {
                self.finish_view3d_plain(cx, layer, base, &before);
            }
            return;
        };
        let arena = &cx.world.arena;
        if !draft.lighting_current(self, arena) {
            let shown = draft.shown == shown_now(arena, layer, draft.model);
            self.end_quick_view();
            if shown {
                self.restore_draft(cx, &draft, &before);
            }
            return;
        }
        let Some(raster) = doc::raster(arena, layer) else {
            return;
        };
        let size = [raster.width(), raster.height()];
        let Some(view) = arena.get_by_id(layer).ok().map(crate::three::View3D::of) else {
            return;
        };
        let model_now = draft
            .model
            .map(|model| snapshot(arena, model, &MODEL_KEYS))
            .unwrap_or_default();
        let changed = |was: &[(&'static str, Option<Value>)],
                       now: Vec<(&'static str, Option<Value>)>| {
            now.into_iter()
                .zip(was.iter())
                .filter(|((_, now), (_, was))| now != was)
                .filter_map(|((key, now), _)| now.map(|now| (key, now)))
                .collect::<Vec<_>>()
        };
        // Never bake an interpolated lens or light into the stored view
        // when the artist edits the drawing style or shadow switches.
        let keyed_light = draft.light_revision.is_some();
        let light = draft
            .camera
            .filter(|(_, shown)| keyed_light && motion::light::apply(*shown, base) != base);
        let (view, layer_changed) = if let Some((_, shown)) = draft.camera {
            let still = Match::Camera.apply(view, shown);
            let still = if keyed_light {
                motion::light::apply(view, still)
            } else {
                still
            };
            let edits = view
                .values()
                .into_iter()
                .zip(still.values())
                .filter(|((_, old), (_, new))| old != new)
                .map(|(_, next)| next)
                .collect::<Vec<_>>();
            (still, edits)
        } else if view == base {
            // A camera dragged back may have written implicit defaults.
            (view, Vec::new())
        } else {
            (
                view,
                changed(&draft.layer_props, snapshot(arena, layer, &view_keys())),
            )
        };
        let model_changed = changed(&draft.model_props, model_now);
        let camera = draft
            .camera
            .filter(|(_, shown)| Match::Camera.apply(*shown, base) != base);
        // Only a change to the underlying layer needs a new static raster.
        let redraw = !layer_changed.is_empty() || !model_changed.is_empty();
        let live_world = crate::three::world::is_world(arena, layer);
        let shaped = model_changed.iter().any(|(key, _)| BODY_KEYS.contains(key));
        let looks = model_changed.iter().any(|(key, _)| LOOK_KEYS.contains(key));
        let label = if shaped {
            tr!("body-shape")
        } else if looks {
            tr!("model-look")
        } else if light.is_some() {
            tr!("light-key-add")
        } else if model_changed.is_empty() {
            tr!("move-camera")
        } else {
            tr!("place-object")
        };
        let mut edit = doc::Edit::new(&label);
        for (key, value) in layer_changed {
            edit = edit.then(SetProperty::new(layer, key, value));
        }
        if let Some(model) = draft.model {
            for (key, value) in model_changed {
                edit = edit.then(SetProperty::new(model, key, value));
            }
        }
        let fine = redraw && !live_world;
        let kept = move |drawn: Option<sue_core::RasterTile2D>,
                         label: &str,
                         paint: &mut Self,
                         cx: &mut AppletContext<'_>| {
            if (fine && drawn.is_none()) || (!redraw && camera.is_none() && light.is_none()) {
                return;
            }
            let mut edit = edit;
            if let Some(drawn) = drawn {
                edit = edit.then(ReplaceComponent::new(layer, drawn, label));
            }
            if let Some((time, view)) = light {
                let step = motion::light::key_with_camera(
                    &cx.world.arena,
                    layer,
                    time,
                    &view,
                    motion::Ease::Smooth,
                    camera.map(|_| paint.extras.world.shots.for_camera(layer)),
                );
                match step {
                    Ok(step) => edit = edit.then(step),
                    Err(error) => return cx.fail(error),
                }
            } else if let Some((time, view)) = camera {
                edit = edit.then(motion::key_camera(
                    &cx.world.arena,
                    layer,
                    time,
                    &view,
                    paint.extras.world.shots.for_camera(layer),
                ));
            }
            Self::apply(cx, edit);
        };
        // The preview stays until it is drawn finely; then everything is
        // back as it was, and what changed is one step.
        let back: later::Done = Box::new(move |paint, cx| {
            paint.end_quick_view();
            paint.restore_draft(cx, &draft, &before);
        });
        let long = fine && later::takes_long(later::pixels(size));
        let kept = std::sync::Arc::new(std::sync::Mutex::new(Some(kept)));
        let named = label.clone();
        self.later_after(cx, &label, long, Some(back), move |arena, _| {
            let drawn = fine
                .then(|| crate::three::buffers_of(arena, layer, &view, size))
                .flatten()
                .and_then(|buffers| crate::three::draw(&buffers, &view));
            let (kept, named) = (std::sync::Arc::clone(&kept), named.clone());
            Ok(Box::new(move |paint, cx| {
                let kept = kept.lock().ok().and_then(|mut kept| kept.take());
                if let Some(kept) = kept {
                    kept(drawn, &named, paint, cx);
                }
            }))
        });
    }

    /// [`Self::finish_view3d`] without a draft: back to `base` and
    /// `before`, then the view now as one step.
    fn finish_view3d_plain(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        base: crate::three::View3D,
        before: &[u8],
    ) {
        let Some(now) = cx
            .world
            .arena
            .get_by_id(layer)
            .ok()
            .map(crate::three::View3D::of)
        else {
            return;
        };
        if now == base {
            self.put_back_pixels(cx, layer, before);
            return;
        }
        if let Ok(entity) = cx.world.arena.get_by_id_mut(layer) {
            let properties = entity.properties_mut();
            for (key, value) in base.values() {
                properties.set(key, value);
            }
        }
        if let Some(into) =
            doc::raster_mut(&mut cx.world.arena, layer).and_then(sue_core::RasterTile2D::bytes_mut)
            && into.len() == before.len()
        {
            into.copy_from_slice(before);
        }
        if let Some(edit) =
            crate::three::set_view(&cx.world.arena, layer, &now, &tr!("move-camera"))
        {
            Self::apply(cx, edit);
        }
    }

    /// Puts `before`, 3D layer `layer`'s pixels from before a drag, back
    /// in place of what the drag showed, and shows them.
    fn put_back_pixels(&mut self, cx: &mut AppletContext<'_>, layer: EntityId, before: &[u8]) {
        if let Some(into) =
            doc::raster_mut(&mut cx.world.arena, layer).and_then(sue_core::RasterTile2D::bytes_mut)
            && into.len() == before.len()
        {
            into.copy_from_slice(before);
        }
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }

    /// `true` while a drag of a 3D layer (its figure, object, body shape
    /// or camera, on the canvas or in Tool Property) shows it in place,
    /// with its quick preview in the layer's pixels.
    pub(crate) fn dragging_3d(&self) -> bool {
        matches!(
            self.gesture,
            Some(
                super::Gesture::Orbit { .. }
                    | super::Gesture::Pose { .. }
                    | super::Gesture::Surface { .. }
            )
        ) || self.view3d_before.is_some()
            || self.pose_before.is_some()
    }

    /// Ends a drag of a 3D layer on the canvas as if it were let go:
    /// drawn finely and kept as one step.
    pub(crate) fn finish_canvas_drag_3d(&mut self, cx: &mut AppletContext<'_>) {
        if !matches!(
            self.gesture,
            Some(
                super::Gesture::Orbit { .. }
                    | super::Gesture::Pose { .. }
                    | super::Gesture::Surface { .. }
            )
        ) {
            return;
        }
        match self.gesture.take() {
            Some(super::Gesture::Surface { stroke, .. }) => self.finish_surface(cx, *stroke),
            Some(super::Gesture::Orbit {
                layer,
                base,
                before,
                ..
            }) => self.finish_view3d(cx, layer, base, before),
            Some(super::Gesture::Pose {
                layer,
                base,
                before,
                stood,
                ..
            }) => self.finish_pose(cx, layer, &base, before, Some(stood)),
            _ => {}
        }
    }

    /// Ends every drag of a 3D layer under way as if it were let go (on
    /// the canvas and in Tool Property): drawn finely and kept.
    pub(crate) fn finish_drag_3d(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_canvas_drag_3d(cx);
        self.finish_panel_drag_3d(cx);
        self.settle_later(cx);
    }

    /// Ends a drag of a 3D layer in Tool Property as if it were let go:
    /// drawn finely and kept as one step.
    pub(crate) fn finish_panel_drag_3d(&mut self, cx: &mut AppletContext<'_>) {
        if let Some((layer, base, before)) = self.pose_before.take() {
            self.pending_pose = None;
            self.pose_release = false;
            self.finish_pose(cx, layer, &base, before, None);
        }
        if let Some((layer, base, before)) = self.view3d_before.take() {
            self.pending_view3d = None;
            self.view3d_release = false;
            self.finish_view3d(cx, layer, base, before);
        }
    }

    /// Takes back every drag of a 3D layer under way (Esc, a second
    /// finger): the layer, its model and its pixels exactly as they were
    /// before it, and nothing recorded.
    pub(crate) fn cancel_drag_3d(&mut self, cx: &mut AppletContext<'_>) {
        if !self.dragging_3d() {
            return;
        }
        self.quick_shown = None;
        self.end_gpu_preview();
        // A control of Tool Property still held changes nothing more
        // until it is let go.
        self.three_held_back = self.view3d_before.is_some() || self.pose_before.is_some();
        let gesture = if matches!(
            self.gesture,
            Some(
                super::Gesture::Orbit { .. }
                    | super::Gesture::Pose { .. }
                    | super::Gesture::Surface { .. }
            )
        ) {
            self.gesture.take()
        } else {
            None
        };
        match gesture {
            Some(super::Gesture::Orbit {
                layer,
                base,
                before,
                ..
            }) => self.put_back_view3d(cx, layer, base, &before),
            Some(super::Gesture::Pose {
                layer,
                base,
                before,
                stood,
                ..
            }) => self.put_back_pose(cx, layer, &base, &before, Some(stood)),
            _ => {}
        }
        if let Some((layer, base, before)) = self.pose_before.take() {
            self.put_back_pose(cx, layer, &base, &before, None);
        }
        if let Some((layer, base, before)) = self.view3d_before.take() {
            self.put_back_view3d(cx, layer, base, &before);
        }
        self.pending_pose = None;
        self.pose_release = false;
        self.pending_view3d = None;
        self.view3d_release = false;
        self.pending_place = None;
        self.pending_shape = None;
        self.pending_look = None;
    }

    /// A figure's pose back to `base` and, when it was moved, to where it
    /// `stood`, with its pixels from `before`.
    fn put_back_pose(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        base: &crate::figure::Pose,
        before: &[u8],
        stood: Option<[Option<f32>; 3]>,
    ) {
        if self.actor_draft.take().is_some() || before.is_empty() {
            return;
        }
        if let Some(model) = crate::figure::of_layer(&cx.world.arena, layer)
            && let Ok(entity) = cx.world.arena.get_by_id_mut(model)
            && crate::figure::Pose::of(entity) != *base
        {
            entity
                .properties_mut()
                .set(crate::figure::POSE, base.to_text());
        }
        if let Some(model) = crate::figure::of_layer(&cx.world.arena, layer)
            && let Ok(entity) = cx.world.arena.get_by_id_mut(model)
            && let Some(stood) = stood
        {
            stand_back(entity, stood);
        }
        self.put_back_pixels(cx, layer, before);
    }

    fn restore_draft(&mut self, cx: &mut AppletContext<'_>, draft: &Draft3d, before: &[u8]) {
        if let Some(model) = draft.model
            && draft.shown.1 != draft.model_props
        {
            restore(&mut cx.world.arena, model, &draft.model_props);
        }
        if draft.camera.is_none() {
            restore(&mut cx.world.arena, draft.layer, &draft.layer_props);
            self.put_back_pixels(cx, draft.layer, draft.pixels.as_deref().unwrap_or(before));
        }
    }

    /// A 3D layer's view, and its model's placement and body shape, back
    /// as they were before a drag (exactly, from the draft when one was
    /// kept, else to `base`), with its pixels from then.
    fn put_back_view3d(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        base: crate::three::View3D,
        before: &[u8],
    ) {
        if self.actor_draft.take().is_some() {
            return;
        }
        match self.three_draft.take().filter(|draft| draft.layer == layer) {
            Some(draft) => self.restore_draft(cx, &draft, before),
            None if before.is_empty() => {}
            None => {
                let now = cx
                    .world
                    .arena
                    .get_by_id(layer)
                    .ok()
                    .map(crate::three::View3D::of);
                if now != Some(base)
                    && let Ok(entity) = cx.world.arena.get_by_id_mut(layer)
                {
                    let properties = entity.properties_mut();
                    for (key, value) in base.values() {
                        properties.set(key, value);
                    }
                }
                self.put_back_pixels(cx, layer, before);
            }
        }
    }

    /// The current layer when it is a 3D layer, and the model it shows.
    pub(crate) fn object_3d(&self, arena: &sue_core::Arena) -> Option<(EntityId, EntityId)> {
        let layer = self
            .layer()
            .filter(|layer| crate::three::is_3d(arena, *layer))?;
        Some((layer, crate::three::model_of(arena, layer)?))
    }

    /// Use the current model as the source and only the other selected
    /// models as destinations. Command queries never render or load a mesh.
    pub(crate) fn can_match_3d(&self, arena: &sue_core::Arena) -> bool {
        self.doc().is_some_and(|doc| {
            !doc.picked.is_empty()
                && self.object_3d(arena).is_some()
                && doc
                    .picked
                    .iter()
                    .any(|&id| crate::three::scene::editable(arena, id))
        })
    }

    pub(crate) fn match_scene(
        &mut self,
        cx: &mut AppletContext<'_>,
        group: crate::three::scene::Match,
    ) {
        let arena = &cx.world.arena;
        let Some((source, _)) = self.object_3d(arena) else {
            return;
        };
        let Some(doc) = self.doc().filter(|doc| !doc.picked.is_empty()) else {
            return;
        };
        match crate::three::scene::match_view_at(
            arena,
            source,
            &doc.picked,
            group,
            self.timeline_time_3d(arena),
        ) {
            Ok(Some(edit)) => {
                Self::apply(cx, edit);
            }
            Ok(None) => cx.notify(tr!("scene-matched")),
            Err(error) => cx.fail(error),
        }
    }

    /// Places the object of the current 3D layer as `next` says, given its
    /// placement now and its model, as one step named `label`. `None`
    /// leaves it.
    pub(crate) fn place_object(
        &mut self,
        cx: &mut AppletContext<'_>,
        label: &str,
        next: impl FnOnce(crate::three::Placement, &sue_core::Entity) -> Option<crate::three::Placement>,
    ) {
        let Some((layer, model)) = self.object_3d(&cx.world.arena) else {
            cx.notify(tr!("pick-a-3d-layer"));
            return;
        };
        let Ok(entity) = cx.world.arena.get_by_id(model) else {
            return;
        };
        let now = self
            .figure_now(&cx.world.arena, layer)
            .map(|sample| sample.place)
            .unwrap_or_else(|| crate::three::Placement::of(entity));
        let Some(next) = next(now, entity).filter(|next| *next != now) else {
            return;
        };
        if let Some(edit) = self.place_figure_edit(&cx.world.arena, layer, next, label) {
            Self::apply(cx, edit);
        }
    }

    /// Put on the ground: the object lifted or lowered so its lowest point
    /// touches the ground, as one step.
    pub(crate) fn ground_object(&mut self, cx: &mut AppletContext<'_>) {
        let sample = self
            .object_3d(&cx.world.arena)
            .and_then(|(id, _)| self.figure_now(&cx.world.arena, id));
        self.place_object(cx, &tr!("put-on-ground"), |place, model| {
            let low = crate::three::lowest_at(model, &place, sample.as_ref().map(|s| &s.pose))?;
            let mut grounded = place;
            grounded.position[1] -= low;
            Some(grounded)
        });
    }

    /// Shapes the drawing figure of the current layer as `next` says,
    /// given its body now, as one step named `label`.
    pub(crate) fn shape_figure(
        &mut self,
        cx: &mut AppletContext<'_>,
        label: &str,
        next: impl FnOnce(crate::figure::Body) -> Option<crate::figure::Body>,
    ) {
        let Some(layer) = self.layer() else {
            return;
        };
        let Some(model) = crate::figure::of_layer(&cx.world.arena, layer)
            .and_then(|model| cx.world.arena.get_by_id(model).ok())
        else {
            cx.notify(tr!("pick-a-drawing-figure-layer"));
            return;
        };
        let now = crate::figure::Body::of(model);
        let Some(next) = next(now).filter(|next| *next != now) else {
            return;
        };
        if let Some(edit) = crate::figure::set_body(&cx.world.arena, layer, &next, label) {
            Self::apply(cx, edit);
        }
    }

    /// Convert to Lines and Tones: the current layer's lines on a new layer
    /// (Line Extraction) and its shading on another as dots (a gray layer
    /// with the Tone effect on), the layer itself hidden, as one step.
    pub(crate) fn lines_and_tones(&mut self, cx: &mut AppletContext<'_>) {
        if let Some(layer) = self
            .layer()
            .filter(|layer| crate::three::is_3d(&cx.world.arena, *layer))
        {
            self.lines_and_tones_3d(cx, layer, false);
            return;
        }
        let (Some(picture), Some(info)) = (self.picture(), self.paintable(&cx.world.arena).ok())
        else {
            cx.fail(tr!("pick-raster-layer-convert-lines-tones"));
            return;
        };
        let Some(raster) = doc::raster(&cx.world.arena, info.id) else {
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
        if [raster.width(), raster.height()] != size || info.style.offset != [0, 0] {
            cx.fail(tr!("move-layer-back-into-place-merge"));
            return;
        }
        let Some(bytes) = raster.bytes() else {
            return;
        };
        let mut lines = bytes.to_vec();
        Filter::LineExtraction {
            sensitivity: 0.5,
            black: 0.12,
            smooth: 1.0,
        }
        .apply(&mut lines, size[0], size[1], None, [0, 0]);
        // The shading: darker is more ink.
        let tones: Vec<u8> = bytes
            .chunks(4)
            .flat_map(|p| {
                let a = f32::from(p[3]) / 255.0;
                let l =
                    (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]))
                        / 255.0;
                let gray = (l * 255.0).round() as u8;
                [
                    gray,
                    gray,
                    gray,
                    ((1.0 - l) * a * 255.0).round().min(255.0) as u8,
                ]
            })
            .collect();
        let tile = |pixels: Vec<u8>| {
            sue_core::RasterTile2D::from_bytes(
                size[0],
                size[1],
                sue_core::PixelFormat::Rgba8,
                pixels,
            )
        };
        let (Ok(lines), Ok(tones)) = (tile(lines), tile(tones)) else {
            return;
        };
        let Ok((spawns, ids)) = doc::add_layers_pixels(
            &cx.world.arena,
            picture,
            Some(info.id),
            vec![(tr!("tones"), tones), (tr!("lines"), lines)],
        ) else {
            return;
        };
        let mut edit = doc::Edit::new(tr!("convert-to-lines-and-tones"));
        for spawn in spawns {
            edit = edit.then(spawn);
        }
        let edit = edit
            .then(SetProperty::new(ids[0], crate::effects::TONE, true))
            .then(SetProperty::new(info.id, picture::VISIBLE, false));
        if Self::apply(cx, edit)
            && let Some(doc) = self.doc_mut()
        {
            doc.layer = Some(ids[1]);
        }
    }

    /// Convert to Lines and Tones for a 3D layer: its outline and folds as
    /// lines, its shading as tone, each on a layer of its own, the 3D layer
    /// hidden, as one step (Clip Studio Paint's LT conversion of 3D).
    pub(crate) fn lines_and_tones_3d(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        vector: bool,
    ) {
        let Some(view) = self.view3d_now(&cx.world.arena, layer) else {
            return;
        };
        let ink = crate::three::Ink3D {
            vector,
            ..crate::three::Ink3D::of(&view)
        };
        self.apply_3d_lines_and_tones(cx, layer, &ink, &doc::LinesAndTones::default());
    }

    /// The two one-click commands and the settings dialog share a
    /// single conversion. Only accepting the result changes the model.
    pub(crate) fn apply_3d_lines_and_tones(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        ink: &crate::three::Ink3D,
        settings: &doc::LinesAndTones,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let long = later::takes_long(later::picture_pixels(&cx.world.arena, picture));
        let time = self.timeline_time_3d(&cx.world.arena);
        let (ink, settings) = (*ink, *settings);
        let label = tr!("lt-3d-title");
        self.later(cx, &label, long, move |arena, _| {
            let (edit, active) = ink.convert_at(arena, picture, layer, &settings, time)?;
            Ok(Box::new(move |paint, cx| {
                if Self::apply(cx, edit)
                    && let Some(doc) = paint.doc_mut()
                {
                    doc.layer = Some(active);
                }
            }))
        });
    }
}

/// A 3D layer and its model as they were before a drag changed them in
/// place: the properties a drag may change (`None` where one was not
/// set) and the layer's pixels.
#[derive(Clone, Debug)]
pub(crate) struct Draft3d {
    layer: EntityId,
    model: Option<EntityId>,
    /// Playhead and live view for a timed gesture.
    camera: Option<(Time, View3D)>,
    /// A timed lighting drag never mutates the source model layer.
    light_revision: Option<u64>,
    layer_props: Vec<(&'static str, Option<Value>)>,
    model_props: Vec<(&'static str, Option<Value>)>,
    /// Only present for a replacement draft or a caller without an
    /// original raster. Ordinary drags keep the gesture's one copy.
    pixels: Option<Vec<u8>>,
    /// The properties as the drag last showed them, to tell a draft whose
    /// drag never ended from one still going.
    shown: Shown,
}

impl Draft3d {
    fn lighting_current(&self, paint: &SuePaint, arena: &Arena) -> bool {
        self.light_revision.is_none_or(|revision| {
            self.camera.map(|(time, _)| time) == paint.camera_time_3d(arena, self.layer)
                && paint.light_target(arena) == Some(self.layer)
                && arena
                    .get_by_id(self.layer)
                    .is_ok_and(|layer| layer.revision() == revision)
        })
    }
}

/// A 3D layer's view properties and its model's, as [`snapshot`] reads
/// them.
type Shown = (
    Vec<(&'static str, Option<Value>)>,
    Vec<(&'static str, Option<Value>)>,
);

/// What [`Draft3d::shown`] compares: layer `layer` and model `model` now.
fn shown_now(arena: &sue_core::Arena, layer: EntityId, model: Option<EntityId>) -> Shown {
    (
        snapshot(arena, layer, &view_keys()),
        model
            .map(|model| snapshot(arena, model, &MODEL_KEYS))
            .unwrap_or_default(),
    )
}

/// The properties that say how an imported model looks and poses.
const LOOK_KEYS: [&str; 4] = [
    crate::model3d::COLORS,
    crate::model3d::MATERIALS,
    crate::model3d::MORPHS,
    crate::figure::LIMITS,
];

/// The properties of a figure's body shape.
const BODY_KEYS: [&str; 10] = [
    crate::figure::GROUND,
    crate::figure::HEIGHT,
    crate::figure::HEADS,
    crate::figure::BUILD,
    crate::figure::SHAPE,
    crate::figure::FOLLOW,
    crate::figure::PARTS_TEXT,
    crate::figure::SIDE,
    crate::figure::GUIDES,
    crate::figure::ANATOMY,
];

/// The properties of a 3D layer's model a drag may change: its placement
/// and a figure's body shape.
const MODEL_KEYS: [&str; 21] = [
    crate::model3d::COLORS,
    crate::model3d::MATERIALS,
    crate::model3d::MORPHS,
    crate::figure::LIMITS,
    crate::figure::GROUND,
    crate::three::OBJECT_X,
    crate::three::OBJECT_Y,
    crate::three::OBJECT_Z,
    crate::three::OBJECT_YAW,
    crate::three::OBJECT_PITCH,
    crate::three::OBJECT_ROLL,
    crate::three::OBJECT_SCALE,
    crate::figure::HEIGHT,
    crate::figure::HEADS,
    crate::figure::BUILD,
    crate::figure::SHAPE,
    crate::figure::FOLLOW,
    crate::figure::PARTS_TEXT,
    crate::figure::SIDE,
    crate::figure::GUIDES,
    crate::figure::ANATOMY,
];

/// The properties of a 3D layer's view.
fn view_keys() -> Vec<&'static str> {
    crate::three::View3D::default()
        .values()
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

/// A body shape as the properties of its model.
fn body_values(body: &crate::figure::Body) -> [(&'static str, Value); 10] {
    [
        (crate::figure::GROUND, Value::from(body.ground)),
        (crate::figure::HEIGHT, Value::from(f64::from(body.height))),
        (crate::figure::HEADS, Value::from(f64::from(body.heads))),
        (crate::figure::BUILD, Value::from(body.build.key())),
        (crate::figure::SHAPE, Value::from(body.shape.to_text())),
        (crate::figure::FOLLOW, Value::from(body.follow)),
        (crate::figure::PARTS_TEXT, Value::from(body.parts_text())),
        (crate::figure::SIDE, Value::from(body.side.key())),
        (crate::figure::GUIDES, Value::from(body.guides)),
        (crate::figure::ANATOMY, Value::from(body.anatomy)),
    ]
}

/// The values of `keys` on entity `id` now.
fn snapshot(
    arena: &sue_core::Arena,
    id: EntityId,
    keys: &[&'static str],
) -> Vec<(&'static str, Option<Value>)> {
    let entity = arena.get_by_id(id).ok();
    keys.iter()
        .map(|key| {
            (
                *key,
                entity.and_then(|entity| entity.property(key)).cloned(),
            )
        })
        .collect()
}

/// Puts the values `props` back on entity `id`, taking away those it did
/// not have.
fn restore(arena: &mut sue_core::Arena, id: EntityId, props: &[(&'static str, Option<Value>)]) {
    if let Ok(entity) = arena.get_by_id_mut(id) {
        let properties = entity.properties_mut();
        for (key, value) in props {
            match value {
                Some(value) => {
                    properties.set(*key, value.clone());
                }
                None => {
                    properties.remove(key);
                }
            }
        }
    }
}

/// Stands the figure model `entity` at `position`, in place (a preview;
/// the pose's undo step records it).
fn stand_at(entity: &mut sue_core::Entity, position: [f32; 3]) {
    for (key, value) in [
        (crate::three::OBJECT_X, position[0]),
        (crate::three::OBJECT_Y, position[1]),
        (crate::three::OBJECT_Z, position[2]),
    ] {
        entity.properties_mut().set(key, f64::from(value));
    }
}

/// How many pixels layer `layer` has.
fn raster_pixels(arena: &sue_core::Arena, layer: EntityId) -> u64 {
    doc::raster(arena, layer).map_or(0, |raster| later::pixels([raster.width(), raster.height()]))
}

/// Puts the figure model `entity` back where it `stood` before a
/// preview moved it: a place it had no property for (nothing had moved
/// it yet) loses the property again, so undo finds the model exactly
/// as it was.
fn stand_back(entity: &mut sue_core::Entity, stood: [Option<f32>; 3]) {
    for (key, value) in [
        (crate::three::OBJECT_X, stood[0]),
        (crate::three::OBJECT_Y, stood[1]),
        (crate::three::OBJECT_Z, stood[2]),
    ] {
        let _ = match value {
            Some(value) => entity.properties_mut().set(key, f64::from(value)),
            None => entity.properties_mut().remove(key),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::ReversibleTransaction;

    #[test]
    fn a_keyed_camera_preview_uses_the_timeline_rate_and_never_borrows_static_pixels() {
        let mut arena = Arena::new();
        let (mut make, picture) = doc::create(&doc::NewPicture {
            width: 80,
            height: 60,
            ..doc::NewPicture::default()
        })
        .unwrap();
        make.apply(&mut arena).unwrap();
        let model = sue_core::Entity::empty("Cube", sue_model::class::MODEL)
            .with_ext(crate::three::shape(0));
        let (mut add, layer) =
            crate::three::new_layer(&arena, picture, None, "Cube", model).unwrap();
        add.apply(&mut arena).unwrap();
        crate::anim::new_timeline(&arena, picture, 12, 24)
            .apply(&mut arena)
            .unwrap();
        let mut paint = SuePaint {
            timeline_on: true,
            ..SuePaint::default()
        };
        paint.sync_docs(&arena);
        paint.doc_mut().unwrap().frame = 9;
        assert!(paint.camera_time_3d(&arena, layer).is_none());
        let time = Time::from_frames(9, sue_core::Rate::new(12, 1));
        let still = View3D::of(arena.get_by_id(layer).unwrap());
        let keyed = View3D { yaw: 90., ..still };
        motion::key_camera(&arena, layer, time, &keyed, motion::Ease::Linear)
            .apply(&mut arena)
            .unwrap();
        assert_eq!(paint.camera_time_3d(&arena, layer), Some(time));
        assert_eq!(paint.view3d_now(&arena, layer), Some(keyed));
        paint.begin_draft(&arena, layer);
        let draft = paint.three_draft.as_mut().unwrap();
        assert!(draft.pixels.is_none());
        let shown = View3D {
            pitch: -15.,
            ..keyed
        };
        draft.camera.as_mut().unwrap().1 = shown;
        assert_eq!(paint.view3d_now(&arena, layer), Some(shown));
        assert_eq!(
            paint.preview_camera_3d(&arena),
            Some((layer, crate::three::Quick::view(&shown, [80, 60])))
        );
        paint.three_draft = None;
        assert_eq!(paint.view3d_now(&arena, layer), Some(keyed));
        paint.timeline_on = false;
        assert_eq!(paint.view3d_now(&arena, layer), Some(still));
        assert!(paint.camera_time_3d(&arena, layer).is_none());
    }

    #[test]
    fn a_camera_drag_keeps_one_copy_until_an_outside_change() {
        let mut arena = sue_core::Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 80,
            height: 60,
            ..doc::NewPicture::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let model = sue_core::Entity::empty("Cube", sue_model::class::MODEL)
            .with_ext(crate::three::shape(0));
        let (mut add, layer) =
            crate::three::new_layer(&arena, picture, None, "Cube", model).unwrap();
        add.apply(&mut arena).unwrap();
        let before = doc::raster(&arena, layer)
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec();
        let mut paint = SuePaint {
            view3d_before: Some((layer, crate::three::View3D::default(), before)),
            ..SuePaint::default()
        };
        paint.begin_draft(&arena, layer);
        assert!(paint.three_draft.as_ref().unwrap().pixels.is_none());
        doc::set(layer, crate::three::YAW, 21.0_f64)
            .apply(&mut arena)
            .unwrap();
        paint.begin_draft(&arena, layer);
        assert_eq!(
            paint.three_draft.unwrap().pixels.unwrap().len(),
            80 * 60 * 4
        );
    }
}
