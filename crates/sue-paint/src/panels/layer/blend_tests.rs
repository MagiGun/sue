//! Open the real palette over artwork in a headless egui window.

use super::*;
use egui::{Event, Key, Modifiers, PointerButton, vec2};
use sue_core::{Arena, Color, PixelFormat, RasterTile2D};

fn button(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn blend_preview_repaints_the_canvas_without_an_edit_until_a_pick() {
    let mut rice = sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).unwrap();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    let context = egui::Context::default();
    theme.apply(&context, None, None);
    let mut cx = AppletContext {
        world: &mut sue_wm::World {
            arena: Arena::new(),
            rice,
        },
        history: &mut sue_core::UndoStack::new(),
        sue_history: None,
        typing: &mut sue_wm::Typing::default(),
        requests: &mut Vec::new(),
        catalog: &sue_wm::Catalog::default(),
        theme: &theme,
        textures: &mut sue_platform::NoTextures,
        audio: None,
        transport: &mut sue_wm::Transport::default(),
        work: &sue_wm::WorkList::default(),
        transfers: &mut sue_wm::Transfers::default(),
        view: sue_wm::ShellView {
            form_factor: sue_platform::FormFactor::Desktop,
            profile: sue_rice::HardwareProfile::Balanced,
            now: sue_core::clock::Instant::now(),
            dt: 0.,
            page: None,
            reveal: 1.,
            interactive: true,
        },
    };
    let (edit, picture) = doc::create(&doc::NewPicture {
        width: 1,
        height: 1,
        paper: Some(Color::srgb8(255, 0, 0)),
        ..Default::default()
    })
    .unwrap();
    assert!(SuePaint::apply(&mut cx, edit));
    let blue = RasterTile2D::from_bytes(1, 1, PixelFormat::Rgba8, vec![0, 0, 255, 255]).unwrap();
    let (add, layer) =
        doc::add_layer_pixels(&cx.world.arena, picture, None, "Ink".to_owned(), blue).unwrap();
    assert!(SuePaint::apply(&mut cx, add));
    assert!(SuePaint::apply(
        &mut cx,
        doc::set(layer, picture::OPACITY, 0.5)
    ));
    let (second, other) = doc::create(&doc::NewPicture {
        width: 1,
        height: 1,
        ..Default::default()
    })
    .unwrap();
    assert!(SuePaint::apply(&mut cx, second));
    let mut paint = SuePaint::default();
    paint.activate(&cx.world.arena, picture);
    paint.toolbox.pick(crate::tools::Tool::Figure);
    cx.view.form_factor = sue_platform::FormFactor::Mobile;
    paint.doc_mut().unwrap().layer = Some(layer);

    let density = Density::Compact;
    let header_area = Rect::from_min_size(pos2(10., 10.), vec2(400., density.control_height()));
    let pad = theme.space(Space::P4);
    let controls = header(header_area, density, pad);
    let field = controls.blend;
    let at = field.center();
    let multiply = pos2(at.x, field.bottom() + 2. * pad + 2.5 * density.row());
    let frame = |paint: &mut SuePaint, cx: &mut AppletContext<'_>, events| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 600.))),
            events,
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| {
            let preview = paint.layer_palette.take_blend_preview();
            paint.sync_canvas_frame(ui, cx, preview.filter(|(id, _)| Some(*id) == paint.layer()));
            paint.draft_keys(ui, [1, 1], cx);
            let current = paint.layer_info(&cx.world.arena);
            paint.blend_and_opacity(ui, header_area, current.as_ref(), cx, &theme);
        });
        output.drop_without_applying_deltas();
        paint.doc().unwrap().compositor.display().0.to_vec()
    };
    let normal = frame(&mut paint, &mut cx, vec![]);
    assert!(!paint.modified(0));
    let revision = cx.world.arena.revision();
    let cursor = cx.history.cursor();
    let depth = cx.history.depth();
    let opacity = controls.track.unwrap().right_center() - vec2(7., 0.);
    let blank = pos2(760., 540.);
    let shape = [[0., 0.], [1., 1.]];
    for target in [None, Some(opacity), Some(blank), Some(multiply)] {
        for events in [
            vec![Event::PointerMoved(at)],
            vec![button(at, true)],
            vec![button(at, false)],
            vec![],
            vec![Event::PointerMoved(multiply)],
            vec![],
        ] {
            frame(&mut paint, &mut cx, events);
        }
        let preview = frame(&mut paint, &mut cx, vec![]);
        assert_ne!(normal, preview);
        assert_eq!(
            paint.layer_palette.blend_preview,
            Some((layer, BlendMode::Multiply))
        );
        assert_eq!(cx.world.arena.revision(), revision);
        assert_eq!(cx.history.cursor(), cursor);
        assert!(!paint.modified(0));
        let style = paint.layer_info(&cx.world.arena).unwrap().style;
        assert_eq!(style.blend, BlendMode::Normal);
        assert_eq!(style.opacity, 0.5);

        paint.polyline = shape.to_vec();
        paint.polyline_for = Some((crate::tools::Tool::Figure, paint.toolbox.current().mode));
        if target == Some(blank) {
            // A same-pass outside tap has no remaining press_origin.
            frame(
                &mut paint,
                &mut cx,
                vec![
                    Event::PointerMoved(blank),
                    button(blank, true),
                    button(blank, false),
                ],
            );
            assert!(!paint.layer_palette.blend_open);
            // Inactive tiled documents keep their last cached display.
            paint.activate(&cx.world.arena, other);
            frame(&mut paint, &mut cx, vec![]);
            let first = paint.docs.iter().find(|d| d.picture == picture).unwrap();
            assert_eq!(first.compositor.display().0, normal);
            assert!(
                first
                    .compositor
                    .view()
                    .is_none_or(|v| v.blend_preview.is_none())
            );
            paint.activate(&cx.world.arena, picture);
        } else if let Some(pos) = target {
            frame(&mut paint, &mut cx, vec![Event::PointerMoved(pos)]);
            frame(&mut paint, &mut cx, vec![button(pos, true)]);
            frame(&mut paint, &mut cx, vec![button(pos, false)]);
        } else {
            frame(&mut paint, &mut cx, vec![key(Key::Escape)]);
        }
        assert_eq!(paint.polyline, shape);
        if target != Some(multiply) {
            assert_eq!(frame(&mut paint, &mut cx, vec![]), normal);
            assert!(!paint.modified(0));
            assert_eq!(cx.world.arena.revision(), revision);
            assert_eq!(cx.history.cursor(), cursor);
        } else {
            assert_eq!(frame(&mut paint, &mut cx, vec![]), preview);
            assert!(paint.layer_palette.blend_preview.is_none());
            assert!(paint.modified(0));
            let style = paint.layer_info(&cx.world.arena).unwrap().style;
            assert_eq!(style.blend, BlendMode::Multiply);
            assert_eq!(style.opacity, 0.5);
            assert!(cx.history.undo(cx.world).unwrap());
            assert_eq!(cx.history.cursor(), cursor);
            assert_eq!(frame(&mut paint, &mut cx, vec![]), normal);
            assert!(cx.history.redo(cx.world).unwrap());
            assert_eq!(frame(&mut paint, &mut cx, vec![]), preview);
            assert!(cx.history.undo(cx.world).unwrap());
            frame(&mut paint, &mut cx, vec![]);
            for events in [
                vec![Event::PointerMoved(at)],
                vec![button(at, true)],
                vec![button(at, false)],
                vec![],
                vec![Event::PointerMoved(multiply)],
                vec![],
                vec![key(Key::Enter)],
            ] {
                frame(&mut paint, &mut cx, events);
            }
            assert_eq!(paint.polyline, shape);
            assert_eq!(
                paint.layer_info(&cx.world.arena).unwrap().style.blend,
                BlendMode::Multiply
            );
            assert_eq!(cx.history.depth(), depth + 1);
        }
    }
}
