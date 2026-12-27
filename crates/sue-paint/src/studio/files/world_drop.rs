//! Only a drop on the canvas being arranged targets the selected camera.
//! File commands, multiple imports and editing a source keep flat placement.

use super::{AppletContext, Entity, EntityId, Path, SuePaint};
use crate::anim::setup;
use crate::panels::tool_property::world::Mode;
use crate::three::world;
use egui::Pos2;

#[derive(Clone, Copy)]
pub(in crate::studio) enum Landing {
    Flat(Pos2),
    World(EntityId, Pos2),
}

impl SuePaint {
    // Models participate in pointer placement, never the multi-picture
    // dialog. Mixed batches keep their dedicated file importers.
    pub(crate) fn accepts_canvas_drop(path: &Path, count: usize) -> bool {
        super::opens(path)
            || (count == 1 && super::has_extension(path, &crate::model3d::EXTENSIONS))
    }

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
        Ok(self.land_member(cx, picture, world, member, edit))
    }

    pub(in crate::studio) fn place_model(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        model: Entity,
        at: Option<Landing>,
    ) -> Result<bool, String> {
        let Some(Landing::World(world, point)) = at else {
            return Ok(self.add_3d_layer(cx, name, model));
        };
        let arena = &cx.world.arena;
        let picture = self.picture().ok_or_else(|| tr!("world-model-pick"))?;
        let view = self
            .view3d_now(arena, world)
            .ok_or_else(|| tr!("world-model-pick"))?;
        let (edit, member) = world::import::model(
            arena,
            picture,
            world,
            &view,
            self.stage_frame(arena).as_ref(),
            model,
            [point.x, point.y],
        )?;
        Ok(self.land_member(cx, picture, world, member, edit))
    }

    fn land_member(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        world: EntityId,
        member: EntityId,
        edit: crate::doc::Edit,
    ) -> bool {
        let edit = setup::with_layer_track(&cx.world.arena, picture, member, edit);
        if !Self::apply(cx, edit) {
            return false;
        }
        if let Some(doc) = self.doc_mut() {
            doc.mask_edit = false;
            doc.set_selection(None);
        }
        self.focus_world(&cx.world.arena, world, Some(member));
        self.extras.world.mode = Mode::Move;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{self, motion};
    use crate::three::{self, Camera, Placement, View3D};
    use egui::pos2;
    use sue_core::txn::SetProperty;
    use sue_model::picture;

    const SIZE: [u32; 2] = [80, 40];

    // A red triangle away from its origin, with a real glTF node transform.
    fn glb() -> Vec<u8> {
        let mut json = br#"{
            "asset":{"version":"2.0"},
            "buffers":[{"byteLength":42}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6}],
            "accessors":[
                {"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-2,-1,0],"max":[2,1,0]},
                {"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}],
            "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
            "nodes":[{"mesh":0,"translation":[2,3,-1]}],
            "scenes":[{"nodes":[0]}],"scene":0
        }"#.to_vec();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = b"glTF".to_vec();
        bytes.extend(2_u32.to_le_bytes());
        bytes.extend((12 + 8 + json.len() as u32 + 8 + 44).to_le_bytes());
        bytes.extend((json.len() as u32).to_le_bytes());
        bytes.extend(b"JSON");
        bytes.extend(json);
        bytes.extend(44_u32.to_le_bytes());
        bytes.extend(b"BIN\0");
        for n in [-2_f32, -1., 0., 2., -1., 0., 0., 1., 0.] {
            bytes.extend(n.to_le_bytes());
        }
        bytes.extend([0, 0, 1, 0, 2, 0, 0, 0]);
        bytes
    }

    #[test]
    fn world_model_drop_samples_camera_and_2d_motion_in_one_undo_step() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            paint.new_world(cx);
            let picture = paint.picture().unwrap();
            let world = paint.layer().unwrap();
            let edit = anim::new_timeline(&cx.world.arena, picture, 12, 24);
            assert!(SuePaint::apply(cx, edit));
            paint.timeline_on = true;
            paint.doc_mut().unwrap().frame = 6;
            let time = paint.timeline_time_3d(&cx.world.arena).unwrap();
            let view = View3D {
                yaw: -24.,
                pitch: 14.,
                pan: [0.7, -0.43],
                travel: 0.9,
                distance: 7.,
                manga: 0.22,
                fov: 46.,
                ..View3D::default()
            };
            let edit =
                motion::key_camera(&cx.world.arena, world, time, &view, motion::Ease::Linear);
            assert!(SuePaint::apply(cx, edit));
            let pose = motion::Pose {
                position: [4., -2.],
                ..motion::Pose::still(SIZE)
            };
            let edit =
                motion::key_transform(&cx.world.arena, world, time, &pose, motion::Ease::Linear)
                    .then(SetProperty::new(world, picture::X, 2_i64))
                    .then(SetProperty::new(world, picture::Y, -1_i64));
            assert!(SuePaint::apply(cx, edit));
            let point = pos2(54.25, 15.25);
            let bytes = glb();
            let before = cx.history.depth();
            paint.extras.world.mode = Mode::Turn;
            paint
                .open_bytes_at(
                    cx,
                    Path::new("Tower.glb"),
                    &bytes,
                    true,
                    Some(Landing::World(world, point)),
                )
                .unwrap();

            assert_eq!(cx.history.depth(), before + 1);
            assert_eq!(paint.layer(), Some(world));
            assert_eq!(paint.extras.world.mode, Mode::Move);
            let member = paint.extras.world.selected.unwrap();
            let arena = &cx.world.arena;
            assert_eq!(world::members(arena, picture, world), [member]);
            let track = |arena: &sue_core::Arena| {
                setup::track_of_layer(anim::timeline(arena, picture).unwrap(), member)
            };
            assert!(track(arena).is_some());
            let source = three::model_of(arena, member).unwrap();
            let model = arena.get_by_id(source).unwrap();
            assert_eq!(
                crate::model3d::file_of(model),
                Some((bytes.as_slice(), "glb"))
            );
            assert_eq!(Placement::of(model), Placement::default());
            let layer = arena.get_by_id(member).unwrap();
            assert_eq!(View3D::of(layer).style, 0);
            let center = Placement::of(layer).apply([2., 3., -1.]);
            let lens = Camera::new(&view, SIZE, ([0.; 3], 2.));
            let target = lens.unproject([48.25, 18.25], world::plane_in_view(&view).position);
            assert!((0..3).all(|i| (center[i] - target[i]).abs() < 0.0001));
            let frame = paint.stage_frame(arena).unwrap();
            let hit = world::render::pick(
                arena,
                picture,
                world,
                &view,
                [point.x, point.y],
                Some(&frame),
                false,
            )
            .unwrap();
            assert_eq!(hit.id, member);
            let image =
                world::render(arena, picture, world, &view, SIZE, Some(&frame), false).unwrap();
            assert!(
                image
                    .bytes()
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0 && p[0] > p[1] && p[0] > p[2])
            );

            assert!(cx.undo(false).unwrap());
            assert!(track(&cx.world.arena).is_none());
            for id in [member, source] {
                assert!(cx.world.arena.get_by_id(id).is_err());
            }
            assert!(cx.undo(true).unwrap());
            assert_eq!(world::owner(&cx.world.arena, member), Some(world));
            assert_eq!(three::model_of(&cx.world.arena, member), Some(source));
            assert!(track(&cx.world.arena).is_some());
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn world_model_drop_from_file_keeps_flat_imports_separate() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            let path = std::env::temp_dir().join(format!("Tower-{}.GLB", EntityId::new()));
            assert!(SuePaint::accepts_canvas_drop(&path, 1));
            assert!(!SuePaint::accepts_canvas_drop(&path, 2));
            assert!(SuePaint::accepts_canvas_drop(Path::new("sky.png"), 2));
            assert!(crate::materials::location(cx).is_none());
            let bytes = glb();
            std::fs::write(&path, &bytes).unwrap();
            paint.new_world(cx);
            let world = paint.layer().unwrap();
            let point = pos2(21., 19.);
            paint.open_dropped_at(cx, &path, point);
            let selected = paint.extras.world.selected;
            // The file command on the same camera still creates a normal layer.
            paint.open_picked_at(cx, &path, true, Some(point));
            std::fs::remove_file(&path).unwrap();
            let arena = &cx.world.arena;
            assert_eq!(world::owner(arena, selected.unwrap()), Some(world));
            let flat = paint.layer().unwrap();
            assert_ne!(flat, world);
            assert!(world::owner(arena, flat).is_none());
            assert!(three::model_of(arena, flat).is_some());
        });
    }

    #[test]
    fn world_model_drop_keeps_skin_and_pose_independent_of_member_placement() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            paint.new_world(cx);
            let world = paint.layer().unwrap();
            let target = Some(Landing::World(world, pos2(26., 12.)));
            let bytes = crate::model3d::sample::post_gltf();
            paint
                .open_bytes_at(cx, Path::new("Post.gltf"), &bytes, true, target)
                .unwrap();
            let member = paint.extras.world.selected.unwrap();
            let arena = &cx.world.arena;
            let source = crate::figure::of_layer(arena, member).unwrap();
            let body = crate::figure::Body::of(arena.get_by_id(source).unwrap());
            assert_eq!(body.joints()[1].name, "Arm");
            let at = Placement::of(arena.get_by_id(member).unwrap());
            let time = sue_core::Time::ZERO;
            let mut pose = motion::figure::current(arena, member, time).unwrap();
            pose.pose.0[1][0] = 20.;
            let key =
                motion::figure::key(arena, member, time, &pose, motion::Ease::Linear).unwrap();
            assert!(SuePaint::apply(cx, key));
            let arena = &cx.world.arena;
            assert_eq!(motion::figure::sample(arena, member, time), Some(pose));
            assert_eq!(Placement::of(arena.get_by_id(member).unwrap()), at);
        });
    }

    #[test]
    fn world_model_drop_rejects_locked_camera_or_bad_bytes_without_flat_fallback() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            paint.new_world(cx);
            let world = paint.layer().unwrap();
            let target = Some(Landing::World(world, pos2(40., 20.)));
            let path = Path::new("Tower.glb");
            let before = cx.history.depth();
            assert!(
                paint
                    .open_bytes_at(cx, path, b"glTF", true, target)
                    .is_err()
            );
            assert_eq!(cx.history.depth(), before);
            assert!(SuePaint::apply(
                cx,
                SetProperty::new(world, picture::LOCKED, true)
            ));
            assert!(paint.open_bytes_at(cx, path, &glb(), true, target).is_err());
            assert_eq!(paint.layer(), Some(world));
            assert!(paint.extras.world.selected.is_none());
            assert_eq!(cx.history.depth(), before + 1);
        });
    }
}
