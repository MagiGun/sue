use sue_core::{Arena, EntityId};
use sue_io::openexr::{File, Part, Window, color, write};
use sue_model::picture;
use sue_wm::AppletContext;

use crate::canvas::with_test_layers;
use crate::dialogs::Dialog;
use crate::doc;
use crate::studio::SuePaint;
use crate::studio::import_many::ImportAs;

/// A picture of 4 by 2 with a part of 2 by 2 at 1, 0 for each layer, all
/// of one linear color.
fn exr(layers: &[(&str, [f32; 4])]) -> Vec<u8> {
    let window = Window {
        x: 1,
        ..Window::of(2, 2)
    };
    let channels = layers
        .iter()
        .flat_map(|(name, pixel)| color(name, &[*pixel; 4]))
        .collect();
    write(&File {
        window: Window::of(4, 2),
        parts: vec![Part {
            window,
            channels,
            ..Part::default()
        }],
        ..File::default()
    })
    .unwrap()
}

const GRAY: [f32; 4] = [0.5, 0.5, 0.5, 1.0];

fn shown(arena: &Arena, picture: EntityId) -> Vec<(String, bool, [i64; 2])> {
    doc::layers(arena, picture)
        .into_iter()
        .map(|info| (info.name, info.style.visible, info.style.offset))
        .collect()
}

fn first_byte(arena: &Arena, layer: EntityId, x: usize) -> u8 {
    doc::raster(arena, layer).unwrap().bytes().unwrap()[x * 4]
}

fn answer(paint: &mut SuePaint, cx: &mut AppletContext<'_>, stops: f64) {
    let Some(Dialog::OpenExr(mut question)) = paint.dialog.take() else {
        panic!("the exposure is asked for");
    };
    question.exposure.value = stops;
    paint.openexr_ok(cx, &question);
}

#[test]
fn a_file_opens_as_a_canvas_with_its_layers() {
    with_test_layers(vec![], |paint, cx, _| {
        let before = paint.picture().unwrap();
        let bytes = exr(&[("", GRAY), ("light", GRAY), ("shadow", [0.0; 4])]);
        paint
            .open_bytes(cx, "shot.exr".as_ref(), &bytes, false)
            .unwrap();
        let canvas = paint.picture().unwrap();
        assert_ne!(canvas, before);
        let arena = &cx.world.arena;
        assert_eq!(
            picture::size(arena.get_by_id(canvas).unwrap()),
            Some([4, 2])
        );
        let layer = |name: &str, on| (name.to_owned(), on, [1, 0]);
        assert_eq!(
            shown(arena, canvas),
            [
                layer("shot", true),
                layer("light", false),
                layer("shadow", false)
            ]
        );
        assert_eq!(paint.layer(), Some(doc::layers(arena, canvas)[0].id));
        assert!(crate::depth::is_deep(arena, canvas));
        assert!(
            doc::raster(arena, paint.layer().unwrap())
                .unwrap()
                .is_deep()
        );
        // Half of the light is 188 on the screen.
        assert_eq!(first_byte(arena, paint.layer().unwrap(), 0), 188);
        assert!(!paint.save_targets.contains_key(&canvas));
    });
}

#[test]
fn layers_brought_onto_a_canvas_come_in_a_folder_as_one_step() {
    with_test_layers(vec![], |paint, cx, _| {
        let canvas = paint.picture().unwrap();
        let before = doc::layers(&cx.world.arena, canvas).len();
        let depth = cx.history.depth();
        let bytes = exr(&[("", GRAY), ("light", GRAY)]);
        paint
            .open_bytes(cx, "shot.exr".as_ref(), &bytes, true)
            .unwrap();
        assert_eq!(cx.history.depth(), depth + 1);
        let arena = &cx.world.arena;
        let layers = doc::layers(arena, canvas);
        assert_eq!(layers.len(), before + 3);
        let folder = doc::folder_of(arena, paint.layer().unwrap()).unwrap();
        assert_eq!(arena.get_by_id(folder).unwrap().name(), "shot");
        assert_eq!(doc::members(arena, canvas, folder).len(), 2);

        // One layer needs no folder. It lands where the file has it.
        paint.doc_mut().unwrap().layer = Some(folder);
        assert!(cx.undo(false).unwrap());
        paint.doc_mut().unwrap().layer = None;
        let bytes = exr(&[("", GRAY)]);
        paint
            .open_bytes(cx, "one.exr".as_ref(), &bytes, true)
            .unwrap();
        let arena = &cx.world.arena;
        assert_eq!(doc::layers(arena, canvas).len(), before + 1);
        assert_eq!(doc::folder_of(arena, paint.layer().unwrap()), None);
        let raster = doc::raster(arena, paint.layer().unwrap()).unwrap();
        assert!(!raster.is_deep(), "a canvas of 8 bits stays one");
        let one = shown(arena, canvas).pop().unwrap();
        assert_eq!(one, ("one".to_owned(), true, [1, 0]));
    });
}

#[test]
fn light_above_white_is_asked_about_once() {
    with_test_layers(vec![], |paint, cx, _| {
        let before = paint.picture().unwrap();
        let bytes = exr(&[("", [2.0, 1.0, 0.5, 1.0])]);
        for name in ["a.exr", "b.exr"] {
            paint.open_bytes(cx, name.as_ref(), &bytes, false).unwrap();
        }
        assert_eq!(paint.picture(), Some(before));
        answer(paint, cx, -1.0);
        assert!(paint.dialog.is_none());
        assert_eq!(paint.docs.len(), 3);
        let arena = &cx.world.arena;
        for doc in &paint.docs[1..] {
            let layer = doc::layers(arena, doc.picture)[0].id;
            let bytes = doc::raster(arena, layer).unwrap().bytes().unwrap();
            assert_eq!(bytes[..4], [255, 188, 137, 255]);
        }
        // Nothing is left to ask of a file that has no such light.
        let bytes = exr(&[("", GRAY)]);
        paint
            .open_bytes(cx, "c.exr".as_ref(), &bytes, false)
            .unwrap();
        assert!(paint.dialog.is_none());

        let broken = paint
            .open_bytes(cx, "d.exr".as_ref(), &bytes[..200], false)
            .unwrap_err();
        assert!(broken.contains("damaged"), "{broken}");
    });
}

#[test]
fn each_file_of_a_batch_goes_on_its_own_page() {
    with_test_layers(vec![], |paint, cx, _| {
        let first = paint.picture().unwrap();
        let folder = std::env::temp_dir().join(format!("sue-exr-pages-{first}"));
        std::fs::create_dir_all(&folder).unwrap();
        let bright = [2.0, 2.0, 2.0, 1.0];
        for name in ["1.exr", "2.exr"] {
            std::fs::write(folder.join(name), exr(&[("", bright)])).unwrap();
        }
        let before = doc::layers(&cx.world.arena, first).len();
        paint.batch_import(cx, &folder);
        std::fs::remove_dir_all(&folder).unwrap();
        let second = paint.picture().unwrap();
        assert_ne!(first, second);
        let Some(Dialog::OpenExr(question)) = paint.dialog.take() else {
            panic!("the exposure is asked for once");
        };
        paint.openexr_ok(cx, &question);
        assert_eq!(paint.picture(), Some(second));
        let named = |page, name: &str| {
            let layers = doc::layers(&cx.world.arena, page);
            layers.iter().filter(|layer| layer.name == name).count()
        };
        assert_eq!(doc::layers(&cx.world.arena, first).len(), before + 1);
        assert_eq!((named(first, "1"), named(first, "2")), (1, 0));
        assert_eq!((named(second, "1"), named(second, "2")), (0, 1));
    });
}

#[test]
fn a_run_of_files_takes_one_answer() {
    with_test_layers(vec![], |paint, cx, _| {
        let canvas = paint.picture().unwrap();
        let paths = [1, 2, 3].map(|n| {
            let path = std::env::temp_dir().join(format!("sue-exr-{canvas}.{n:04}.exr"));
            let light = if n == 3 { 2.0 } else { 0.5 };
            let bytes = exr(&[("", [light, light, light, 1.0]), ("light", GRAY)]);
            std::fs::write(&path, bytes).unwrap();
            path
        });
        for (how, layers) in [(ImportAs::Layers, 3), (ImportAs::Frames, 4)] {
            let before = doc::layers(&cx.world.arena, canvas).len();
            paint.ask_import_many(cx, paths.to_vec());
            let Some(Dialog::ImportMany(mut many)) = paint.dialog.take() else {
                panic!("the pictures are asked about");
            };
            many.how = how;
            many.exposure.as_mut().unwrap().value = -1.0;
            paint.import_many_ok(cx, &many);
            assert!(paint.dialog.is_none());
            let arena = &cx.world.arena;
            let made = doc::layers(arena, canvas);
            assert_eq!(made.len(), before + layers, "{how:?}");
            let first = made.iter().find(|info| info.name.ends_with("0001"));
            let tile = doc::raster(arena, first.unwrap().id).unwrap();
            // One flat picture. A cel takes the size of the canvas.
            let pixels = tile.bytes().unwrap().as_chunks::<4>().0;
            assert!(pixels.contains(&[137, 137, 137, 255]));
            assert!(pixels.iter().all(|p| p[3] == 0 || p[0] == 137));
            assert!(cx.undo(false).unwrap());
        }
        // Dropped, they come one after another, the bright one last.
        for path in &paths {
            paint.add_to_import_many(cx, path);
        }
        let Some(Dialog::ImportMany(many)) = &mut paint.dialog else {
            panic!("the pictures are asked about");
        };
        assert!(many.exposure.is_none());
        many.look();
        assert!(many.exposure.is_some());
        for path in paths {
            std::fs::remove_file(path).unwrap();
        }
    });
}
