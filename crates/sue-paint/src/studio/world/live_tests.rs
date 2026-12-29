//! Exercise native source selection with the same camera and inspector
//! actions used by the stage. No rendering window is needed.

use super::*;
use crate::{anim, doc, lettering};
use sue_model::picture;

#[test]
fn live_folder_edits_the_child_and_keys_the_root() {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        let picture = paint.picture().unwrap();
        paint.new_world(cx);
        let camera = paint.layer().unwrap();
        let (spawn, ink) =
            doc::add_vector_layer(&cx.world.arena, picture, None, "Ink".to_owned()).unwrap();
        assert!(SuePaint::apply(cx, spawn));
        let (edit, inner) = doc::new_folder(&cx.world.arena, picture, Some(ink), true);
        assert!(SuePaint::apply(cx, edit));
        let (edit, folder) = doc::new_folder(&cx.world.arena, picture, Some(inner), true);
        assert!(SuePaint::apply(cx, edit));
        let edit = setup::create_timeline(
            &cx.world.arena,
            picture,
            12,
            12,
            &setup::Settings::named("Credits"),
        );
        assert!(SuePaint::apply(cx, edit));
        paint.timeline_on = true;
        paint.world_action(cx, Action::Attach(folder));
        let arena = &cx.world.arena;
        assert_eq!(world::owner(arena, ink), Some(camera));
        assert_eq!(world::member(arena, ink), folder);
        assert_eq!(paint.extras.world.selected, Some(folder));

        let depth = cx.history.depth();
        paint.world_action(cx, Action::Draw(ink));
        paint.world_action(cx, Action::Cel(folder, CelAction::Animate));
        assert_eq!(cx.history.depth(), depth);
        assert_eq!(paint.layer(), Some(camera));
        assert!(paint.extras.world.projected.is_none());

        paint.world_action(cx, Action::Edit(ink));
        assert_eq!(paint.layer(), Some(ink));
        assert_eq!(paint.key_target_layer(&cx.world.arena), Some(folder));
        assert_eq!(paint.world_canvas_state(&cx.world.arena).0, Some(ink));
        assert_eq!(paint.toolbox.tool(), Tool::Operation);
        paint.enter_world(cx);
        assert_eq!(paint.layer(), Some(camera));
        assert_eq!(paint.extras.world.selected, Some(folder));
        paint.world_action(cx, Action::Edit(folder));
        assert_eq!(paint.layer(), Some(ink));
        assert_eq!(cx.history.depth(), depth);

        // Previewing a framed folder never enables raster projection.
        paint.world_action(cx, Action::Frame(ink));
        assert_eq!(paint.layer(), Some(camera));
        assert!(paint.extras.world.projected.is_none());
        paint.world_action(cx, Action::Back);
        assert_eq!(paint.layer(), Some(ink));
        assert_eq!(paint.world_canvas_state(&cx.world.arena).0, Some(ink));

        let at = Placement {
            position: [0.25, 0., -1.],
            ..Placement::default()
        };
        paint.world_action(cx, Action::Place(ink, at));
        paint.world_action(cx, Action::PlaneFacing(ink, Some(false)));
        paint.world_action(cx, Action::KeyMember(ink));
        let arena = &cx.world.arena;
        assert_eq!(world::plane_facing(arena, folder), Some(false));
        assert_eq!(world::plane_facing(arena, ink), None);
        assert!(motion::placement_keyed(arena, folder));
        assert!(!motion::placement_keyed(arena, ink));
        assert_eq!(paint.world_at(arena, ink).unwrap().position, at.position);
        assert_eq!(
            anim::timeline(arena, picture)
                .unwrap()
                .tracks
                .iter()
                .filter(|row| setup::track_layer(row) == Some(folder))
                .count(),
            1
        );

        paint.world_action(cx, Action::Detach(ink));
        assert!(world::owner(&cx.world.arena, ink).is_none());
        assert_eq!(paint.world_canvas_state(&cx.world.arena).0, None);
        assert_eq!(doc::folder_of(&cx.world.arena, ink), Some(inner));
        assert!(crate::vector::is_vector(&cx.world.arena, ink));
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(world::owner(&cx.world.arena, ink), Some(camera));
    });
}

#[test]
fn native_type_opens_in_the_text_tool_and_stays_editable() {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        let page = paint.picture().unwrap();
        paint.new_world(cx);
        let camera = paint.layer().unwrap();
        let [w, h] = picture::size(cx.world.arena.get_by_id(page).unwrap()).unwrap();
        let mut words = lettering::Lettering::new([3., 4.], [1, 2, 3]);
        words.content = "Title".to_owned();
        words.size = 12.;
        let layer = lettering::text_layer(&words, w, h).unwrap();
        let title = layer.id();
        let spawn = doc::landed(&cx.world.arena, page, None, layer);
        assert!(SuePaint::apply(cx, spawn));
        paint.touch.handheld = true;
        paint.show_palette(crate::dock::Palette::ToolProperty);
        assert!(paint.sheet.is_some());
        paint.world_action(cx, Action::Attach(title));
        assert!(paint.sheet.is_none());
        assert!(!paint.touch.fullscreen);
        paint.world_action(cx, Action::Edit(title));
        assert_eq!(paint.toolbox.tool(), Tool::Text);
        assert_eq!(paint.layer(), Some(title));
        assert_eq!(paint.world_canvas_state(&cx.world.arena).0, Some(title));
        let [left, top, ..] = lettering::area_of(cx.world.arena.get_by_id(title).unwrap()).unwrap();
        paint.text_at(egui::pos2(left, top), cx);
        let typing = paint.typing.as_mut().unwrap();
        assert_eq!(typing.layer, Some(title));
        typing.lettering.content = "Final".to_owned();
        let depth = cx.history.depth();
        paint.touch.fullscreen = true;
        paint.enter_world(cx);
        assert!(paint.sheet.is_none());
        assert!(!paint.touch.fullscreen);
        assert!(paint.typing.is_none());
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(paint.layer(), Some(camera));
        assert_eq!(paint.world_canvas_state(&cx.world.arena).0, None);
        let entity = cx.world.arena.get_by_id(title).unwrap();
        assert_eq!(lettering::Lettering::of(entity).unwrap().content, "Final");
        assert_eq!(world::owner(&cx.world.arena, title), Some(camera));
    });
}

#[test]
fn the_palette_attaches_an_existing_track_and_paints_only_its_held_cel() {
    crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
        let page = paint.picture().unwrap();
        let timeline = anim::new_timeline(&cx.world.arena, page, 12, 120);
        assert!(SuePaint::apply(cx, timeline));
        let mut sequence = anim::timeline(&cx.world.arena, page).unwrap().clone();
        let folder = anim::track_folder(&sequence.tracks[0]).unwrap();
        let [first, last] =
            [(0, [255, 0, 0, 255]), (60, [0, 0, 255, 255])].map(|(frame, color)| {
                let (add, id) = doc::add_raster_layer(
                    &cx.world.arena,
                    page,
                    Some(folder),
                    frame.to_string(),
                    Some(color),
                )
                .unwrap();
                assert!(SuePaint::apply(cx, add));
                sequence = anim::assign(&sequence, 0, frame, Some(id), page, 120);
                id
            });
        assert!(SuePaint::apply(cx, anim::set(page, sequence, "Keys")));
        paint.timeline_on = true;
        paint.pick_layers(&cx.world.arena, &[folder], crate::select::Op::Replace);
        paint.new_world(cx);
        let camera = paint.layer().unwrap();
        assert_eq!(doc::folder_of(&cx.world.arena, camera), None);
        let before = anim::timeline(&cx.world.arena, page).unwrap().clone();
        let depth = cx.history.depth();
        assert!(!world::can_attach(&cx.world.arena, page, camera, first));
        assert!(!world::can_attach(&cx.world.arena, page, camera, last));
        paint.pick_layers(&cx.world.arena, &[folder], crate::select::Op::Replace);
        paint.touch.handheld = true;
        paint.attach_to_world(cx);
        assert!(paint.sheet.is_none());
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(paint.layer(), Some(camera));
        assert_eq!(paint.extras.world.selected, Some(folder));
        assert_eq!(anim::timeline(&cx.world.arena, page), Some(&before));
        for (frame, id) in [(12, first), (60, last), (12, first)] {
            paint.doc_mut().unwrap().frame = frame;
            assert_eq!(paint.world_source(&cx.world.arena, folder), Some(id));
            paint.world_action(cx, Action::Draw(folder));
            assert!(paint.sheet.is_none());
            assert_eq!(paint.layer(), Some(id));
            assert_eq!(paint.key_target_layer(&cx.world.arena), Some(folder));
            assert_eq!(paint.extras.world.projected, Some(id));
            paint.enter_world(cx);
            assert_eq!(paint.layer(), Some(camera));
            assert_eq!(paint.extras.world.selected, Some(folder));
        }
        assert_eq!(cx.history.depth(), depth + 1);
        paint.world_action(cx, Action::Detach(folder));
        assert_eq!(world::owner(&cx.world.arena, first), None);
        assert_eq!(anim::timeline(&cx.world.arena, page), Some(&before));
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(world::owner(&cx.world.arena, last), Some(camera));
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(world::owner(&cx.world.arena, last), None);
        assert_eq!(anim::timeline(&cx.world.arena, page), Some(&before));
    });
}
