//! Layer navigation on held drawings and in a scrolled palette.

use super::*;
use crate::{anim, canvas::with_test_layers, phone::Sheet};
use egui::vec2;

fn sample() -> (Vec<u8>, bool) {
    (vec![120; 80 * 40 * 4], false)
}

#[test]
fn collapsing_and_revealing_a_held_cel_preserves_the_drawing_and_tracks() {
    with_test_layers(vec![sample(), sample(), sample()], |paint, cx, layers| {
        let picture = paint.picture().unwrap();
        let (edit, track_folder, track) = anim::add_folder(&cx.world.arena, picture, None);
        assert!(SuePaint::apply(cx, edit));
        let (edit, cel) = doc::new_folder(&cx.world.arena, picture, Some(layers[0]), true);
        assert!(SuePaint::apply(cx, edit));
        let nest = doc::set_folder(&cx.world.arena, cel, Some(track_folder)).unwrap();
        assert!(SuePaint::apply(cx, nest));
        let (edit, other) = doc::new_folder(&cx.world.arena, picture, Some(layers[1]), true);
        assert!(SuePaint::apply(cx, edit));
        let seq = anim::timeline(&cx.world.arena, picture).unwrap();
        let seq = anim::assign(seq, track, 0, Some(cel), picture, 24);
        assert!(SuePaint::apply(cx, anim::set(picture, seq.clone(), "Hold")));
        // An existing timeline need not have a track for every loose layer.
        assert!(anim::setup::track_of_layer(&seq, layers[2]).is_none());
        let ink = layers[0];
        let pixels = doc::raster(&cx.world.arena, ink).unwrap().clone();
        paint.timeline_on = true;
        let current = paint.doc_mut().unwrap();
        current.frame = 5;
        current.track = track;
        current.layer = Some(ink);
        current.picked = vec![layers[2]];
        paint.layer_palette.search = Some(SearchLayer {
            text: "absent".into(),
            kind: 0,
        });
        let depth = cx.history.depth();
        let open =
            |arena: &sue_core::Arena| [track_folder, cel, other].map(|id| doc::is_open(arena, id));
        assert_eq!(open(&cx.world.arena), [true; 3]);
        paint.run("layer.collapse_all", cx);
        assert_eq!(open(&cx.world.arena), [false; 3]);
        assert_eq!(paint.layer_palette.reveal, Some(track_folder));
        assert!(paint.layer_palette.search.is_none());
        assert_eq!(folded_parent(&cx.world.arena, ink), Some(track_folder));
        assert!(!paint.state("layer.collapse_all", &Facts::of(cx)).enabled);
        paint.run("layer.collapse_all", cx);
        assert_eq!(cx.history.depth(), depth + 1);
        assert_eq!(anim::timeline(&cx.world.arena, picture), Some(&seq));

        paint.run("layer.reveal_active", cx);
        assert_eq!(open(&cx.world.arena), [true, true, false]);
        assert_eq!(paint.layer_palette.reveal, Some(ink));
        assert_eq!(folded_parent(&cx.world.arena, ink), None);
        assert_eq!(cx.history.depth(), depth + 2);
        assert_eq!(paint.layer(), Some(ink));
        assert_eq!(paint.doc().unwrap().picked, [layers[2]]);
        assert_eq!(paint.doc().unwrap().frame, 5);
        assert_eq!(paint.editing_cel(&cx.world.arena), Some(cel));
        assert_eq!(anim::timeline(&cx.world.arena, picture), Some(&seq));
        assert_eq!(doc::raster(&cx.world.arena, ink), Some(&pixels));
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(open(&cx.world.arena), [false; 3]);
        assert!(cx.history.undo(cx.world).unwrap());
        assert_eq!(open(&cx.world.arena), [true; 3]);
        assert!(cx.history.redo(cx.world).unwrap());

        // Revealing a folder does not open it or its siblings.
        paint.doc_mut().unwrap().layer = Some(cel);
        paint.run("layer.reveal_active", cx);
        assert_eq!(open(&cx.world.arena), [true, false, false]);
        assert_eq!(paint.layer_palette.reveal, Some(cel));
        assert_eq!(folded_parent(&cx.world.arena, ink), Some(cel));
        assert_eq!(folded_parent(&cx.world.arena, cel), None);
    });
}

#[test]
fn reveal_scrolls_to_a_distant_open_row_on_desktop_and_phone_without_an_edit() {
    with_test_layers(vec![sample(); 24], |paint, cx, ids| {
        let active = ids[3];
        paint.doc_mut().unwrap().layer = Some(active);
        let revision = cx.world.arena.revision();
        let depth = cx.history.depth();
        let stack = doc::layers(&cx.world.arena, paint.picture().unwrap());
        let name = cx.world.arena.get_by_id(active).unwrap().name().to_owned();
        let area = Rect::from_min_size(pos2(8., 8.), vec2(320., 280.));
        for touch in [false, true] {
            paint.sheet = touch.then_some(Sheet::Layers);
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let theme = cx.theme;
            theme.apply(&ctx, None, None);
            let frame = |paint: &mut SuePaint, cx: &mut AppletContext<'_>| {
                let input = egui::RawInput {
                    screen_rect: Some(area.expand(8.)),
                    ..Default::default()
                };
                let output = ctx.run_ui(input, |ui| {
                    if touch {
                        Density::Touch.scope(ui, |ui| paint.touch_layer_list(ui, area, cx, theme));
                    } else {
                        paint.layer_rows(
                            ui,
                            area,
                            "one",
                            &stack,
                            cx,
                            theme,
                            &mut RowEvents::default(),
                        );
                    }
                });
                let visible = if touch {
                    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
                    tree.nodes.iter().any(|(_, node)| {
                        node.label() == Some(name.as_str())
                            && node
                                .bounds()
                                .is_some_and(|b| area.contains(pos2(b.x0 as f32, b.y0 as f32)))
                    })
                } else {
                    ctx.read_response(Id::unique(("sue-paint-thumb", active.to_u128())))
                        .is_some_and(|row| area.contains(row.rect.center()))
                };
                output.drop_without_applying_deltas();
                visible
            };
            assert!(!frame(paint, cx));
            paint.run("layer.reveal_active", cx);
            frame(paint, cx);
            frame(paint, cx);
            assert!(
                frame(paint, cx),
                "active row scrolled into view, touch={touch}"
            );
            assert_eq!(paint.layer_palette.reveal, None);
            assert_eq!(paint.layer(), Some(active));
            assert_eq!(cx.history.depth(), depth);
            assert_eq!(cx.world.arena.revision(), revision);
        }
    });
}
