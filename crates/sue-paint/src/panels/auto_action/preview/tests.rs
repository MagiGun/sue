use sue_core::{PixelFormat, RasterTile2D, ReversibleTransaction, UndoStack};

use super::*;
use crate::panels::auto_action::AutoActions;

fn checked(command: &str) -> Row {
    Row::new(command, None, true, false)
}

#[test]
fn auto_preview_playback_checks_the_whole_recording_including_parameterized_steps() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for action in AutoActions::builtin() {
        assert_eq!(
            blocked_step(&action.playing_steps()),
            None,
            "{}",
            action.name
        );
    }
    let mut action = AutoAction::new(
        "Drawing",
        &[
            "auto.stroke.subtool.pen.G-pen 1,2,0.8",
            "layer.move_by.-1",
            "filter.brightness",
            "layer.new",
        ],
    );
    action.set_dialog(2, true);
    action.set_settings(2, "filter:brightness:0.1,0.2");
    assert_eq!(blocked_step(&action.playing_steps()), None);
    for blocked in [
        "file.save",
        "unknown.step",
        "auto.run.drawing",
        "auto.play",
        "auto.preview",
    ] {
        action.steps.push(blocked.to_owned());
        assert!(blocked_step(&action.playing_steps()).is_some(), "{blocked}");
        action.steps.pop();
    }
}

#[test]
fn auto_preview_accepts_only_matching_bounded_values_and_safe_order() {
    let invert = checked("filter.invert");
    let duplicate = checked("layer.duplicate");
    assert!(Plan::compile(&[]).is_err());
    assert!(Plan::compile(&[invert.clone(), duplicate.clone()]).is_err());
    assert!(Plan::compile(&[duplicate.clone(), duplicate.clone()]).is_err());
    assert!(Plan::compile(&[checked("layer.new"), invert.clone()]).is_err());
    assert!(Plan::compile(&[duplicate, invert]).is_ok());
    for (command, settings) in [
        ("filter.invert", "filter:brightness:0,0"),
        ("filter.brightness", "filter:brightness:0,NaN"),
        ("filter.brightness", "filter:brightness:0"),
        ("filter.brightness", "filter:brightness:0,0,"),
        ("filter.brightness", "filter:hue:0,0,0"),
        ("filter.hue", "filter:hue:181,0.1,0"),
        ("filter.gaussian", "filter:gaussian=inf"),
        ("filter.posterize", "filter:posterize:2.5"),
        ("filter.binarize", "filter:binarize:-1"),
        ("filter.mosaic", "filter:mosaic=65535"),
    ] {
        let bad = Row::new(command, Some(settings), true, false);
        assert!(bad.problem.is_some(), "{command}/{settings}");
        assert!(Plan::compile(&[checked("filter.invert"), bad]).is_err());
    }
}

#[test]
fn auto_preview_copies_only_active_steps_as_standard_actions() {
    let rows = [
        Row::new("unknown.command", None, false, true),
        checked("layer.duplicate"),
        Row::new(
            "filter.brightness",
            Some("filter:brightness:0.1,-0.4"),
            true,
            true,
        ),
        checked("filter.invert"),
    ];
    let action = plan::action_copy(&rows, "Edited").unwrap();
    let restored = AutoActions::parse(&AutoActions::write(&[action]));
    assert_eq!(
        restored[0].steps,
        ["layer.duplicate", "filter.brightness", "filter.invert"]
    );
    assert_eq!(restored[0].settings(1), Some("filter:brightness:0.1,-0.4"));
    assert!(!restored[0].shows_dialog(1));
    // Every supported filter's defaults must also be native playback
    // settings that this editor can open again without losing precision.
    for schema in plan::SCHEMAS {
        let row = checked(schema.command);
        let copy = plan::action_copy(std::slice::from_ref(&row), "Test").unwrap();
        let restored = Row::new(&copy.steps[0], copy.settings(0), true, false);
        assert_eq!(restored.problem, None, "{}", schema.command);
        assert_eq!(restored.values, row.values, "{}", schema.command);
    }
}

#[test]
fn auto_preview_sample_and_full_size_apply_agree_on_offset_selection_in_one_undo() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 2,
        height: 1,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture)[0].id;
    let before = [10, 20, 30, 255, 60, 70, 80, 255];
    let expected = [245, 235, 225, 255, 60, 70, 80, 255];
    doc::rewrite(&arena, layer, "Paint", |pixels, _, _| {
        pixels.copy_from_slice(&before)
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let selection = Selection::from_mask(2, 1, vec![0, 255]).unwrap();
    let target = Target {
        picture,
        layer,
        view: 0,
        revision: arena.revision(),
        layer_revision: 0,
        offset: [1, 0],
        selection: Some(fingerprint(&selection)),
    };
    let plan = Plan::compile(&[checked("layer.duplicate"), checked("filter.invert")]).unwrap();
    let mut sample = Sample::capture(&arena, &target, Some(&selection)).unwrap();
    plan.apply(
        &mut sample.pixels,
        sample.size,
        sample.selection.as_ref(),
        [0, 0],
        sample.scale,
    );
    assert_eq!(sample.pixels, expected);
    let (edit, copy) = make_edit(&arena, &target, &plan, Some(&selection), "Test")
        .unwrap()
        .unwrap();
    assert!(doc::raster(&arena, copy).is_none());
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(source_pixels(&arena, copy).unwrap().0, expected);
    assert_eq!(source_pixels(&arena, layer).unwrap().0, before);
    assert_eq!(history.depth(), 1);
    assert!(history.undo(&mut arena).unwrap());
    assert!(doc::raster(&arena, copy).is_none());
    assert_eq!(source_pixels(&arena, layer).unwrap().0, before);
    assert!(history.redo(&mut arena).unwrap());
    assert_eq!(source_pixels(&arena, copy).unwrap().0, expected);
    let neutral = Plan::compile(&[checked("filter.invert"), checked("filter.invert")]).unwrap();
    assert!(
        make_edit(&arena, &target, &neutral, None, "Neutral")
            .unwrap()
            .is_none()
    );
}

fn action_book(count: usize) -> (Arena, Vec<EntityId>, Target, String) {
    let mut arena = Arena::new();
    let spec = doc::NewPicture {
        width: 3,
        height: 2,
        paper: None,
        ..Default::default()
    };
    let (mut edit, _, ids) = crate::story::create(&spec, count, "Dawn", true).unwrap();
    edit.apply(&mut arena).unwrap();
    for &id in &ids {
        let layer = doc::layers(&arena, id)[0].id;
        doc::rewrite(&arena, layer, "Paint", |rgba, _, _| rgba.fill(123))
            .unwrap()
            .unwrap()
            .apply(&mut arena)
            .unwrap();
    }
    let info = &doc::layers(&arena, ids[0])[0];
    let target = Target {
        picture: ids[0],
        layer: info.id,
        view: 1,
        revision: arena.revision(),
        layer_revision: info.revision,
        selection: None,
        offset: [0, 0],
    };
    (arena, ids, target, info.name.clone())
}

#[test]
fn auto_preview_book_reviews_named_pages_and_undoes_as_one() {
    let (mut arena, ids, target, name) = action_book(80);
    let mut book = batch::Batch::open(&arena, &target, &name).unwrap();
    assert_eq!(book.count(), 80);
    book.pages[7].checked = false;
    let plan = Plan::compile(&[checked("layer.duplicate"), checked("filter.invert")]).unwrap();
    let (edit, changed) = book.prepare(&arena, &plan, "Run").unwrap();
    assert_eq!(changed, 79);
    let mut history = UndoStack::new();
    history.apply(&mut arena, edit).unwrap();
    assert_eq!(history.depth(), 1);
    for (i, &id) in ids.iter().enumerate() {
        let layers = doc::layers(&arena, id);
        assert_eq!(layers.len(), if i == 7 { 1 } else { 2 });
        assert_eq!(source_pixels(&arena, layers[0].id).unwrap().0[0], 123);
        if i != 7 {
            assert_eq!(source_pixels(&arena, layers[1].id).unwrap().0[0], 132);
        }
    }
    history.undo(&mut arena).unwrap();
    assert!(ids.iter().all(|id| doc::layers(&arena, *id).len() == 1));
    history.redo(&mut arena).unwrap();
    assert_eq!(doc::layers(&arena, ids[79]).len(), 2);
}

#[test]
fn auto_preview_book_skips_ambiguous_missing_and_locked_and_refuses_stale_pixels() {
    let (mut arena, ids, mut target, name) = action_book(4);
    let second = doc::layers(&arena, ids[1])[0].id;
    arena.get_by_id_mut(second).unwrap().set_name("Different");
    let third = doc::layers(&arena, ids[2])[0].id;
    let (mut copy, id) = doc::duplicate(&arena, ids[2], third).unwrap();
    copy.apply(&mut arena).unwrap();
    arena.get_by_id_mut(id).unwrap().set_name(&name);
    let fourth = doc::layers(&arena, ids[3])[0].id;
    sue_core::txn::SetProperty::new(fourth, sue_model::picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let mut book = batch::Batch::open(&arena, &target, &name).unwrap();
    assert_eq!(book.count(), 1);
    assert!(book.pages[1..].iter().all(|p| p.layer.is_err()));
    book.pages[0].checked = false;
    assert!(book.validate().is_err());
    book.pages[0].checked = true;
    target.selection = Some(1);
    assert!(batch::Batch::open(&arena, &target, &name).is_none());
    doc::raster_mut(&mut arena, target.layer)
        .unwrap()
        .bytes_mut()
        .unwrap()[0] = 42;
    let plan = Plan::compile(&[checked("filter.invert")]).unwrap();
    assert!(book.prepare(&arena, &plan, "Stale").is_err());
    assert_eq!(source_pixels(&arena, target.layer).unwrap().0[0], 42);
}

#[test]
fn auto_preview_protects_alpha_and_hidden_or_locked_ancestors() {
    use sue_core::txn::SetProperty;
    use sue_model::picture::{ALPHA_LOCKED, LOCKED, VISIBLE};
    for (prop, value) in [(ALPHA_LOCKED, true), (LOCKED, true), (VISIBLE, false)] {
        let (mut arena, ids, target, name) = action_book(2);
        let owner = if prop == ALPHA_LOCKED {
            target.layer
        } else {
            let (mut add, folder) = doc::new_folder(&arena, ids[0], Some(target.layer), false);
            add.apply(&mut arena).unwrap();
            doc::set_folder(&arena, target.layer, Some(folder))
                .unwrap()
                .apply(&mut arena)
                .unwrap();
            folder
        };
        assert!(batch::writable(&arena, target.layer).is_ok());
        SetProperty::new(owner, prop, value)
            .apply(&mut arena)
            .unwrap();
        assert!(batch::writable(&arena, target.layer).is_err(), "{prop}");
        assert!(batch::Batch::open(&arena, &target, &name).is_none());
    }
}

#[test]
fn auto_preview_detail_uses_native_pixels_at_the_requested_edge() {
    let mut arena = Arena::new();
    let (mut create, picture) = doc::create(&doc::NewPicture {
        width: 3072,
        height: 30,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let layer = doc::layers(&arena, picture)[0].id;
    doc::rewrite(&arena, layer, "Stripe", |pixels, _, _| {
        for (i, px) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            px.copy_from_slice(&[i as u8, 1, 2, 255]);
        }
    })
    .unwrap()
    .unwrap()
    .apply(&mut arena)
    .unwrap();
    let target = Target {
        picture,
        layer,
        view: 0,
        revision: arena.revision(),
        layer_revision: 0,
        offset: [0, 0],
        selection: None,
    };
    let sample = Sample::capture_at(&arena, &target, None, Some([1., 1.])).unwrap();
    assert_eq!(sample.size, [192, 30]);
    assert_eq!(sample.scale, 1.);
    assert_eq!(&sample.pixels[..8], &[64, 1, 2, 255, 65, 1, 2, 255]);
    assert_eq!(sample.pixels[sample.pixels.len() - 4], 255);
}

/// The actions Batch Convert offers of `auto`, painting in red.
fn offered(auto: &AutoActions) -> Vec<sue_wm::Treatment> {
    auto.picture_actions([200, 0, 0], [255; 3])
}

fn tile(width: u32, height: u32, pixels: Vec<u8>) -> RasterTile2D {
    RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).unwrap()
}

/// A scan is far larger than what is worked out at once: the picture
/// handed back has every step done to it, the last one too.
#[test]
fn an_action_on_a_large_file_does_every_step() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut auto = AutoActions::default();
    let steps = ["edit.flip_v", "layer.merge_visible", "filter.invert"];
    auto.sets.push(AutoAction::new("Scan", &steps));
    let (width, height) = (2_100, 2_300);
    let row = |y: u32| [(y / 10) as u8, 100, 0, 255].repeat(width as usize);
    let picture = tile(width, height, (0..height).flat_map(row).collect());
    let actions = offered(&auto);
    let scan = actions.iter().find(|one| one.name == "Scan").unwrap();
    let made = (scan.apply)(picture).unwrap();
    let bytes = made.bytes().unwrap();
    assert_eq!(&bytes[..4], &[255 - 229, 155, 255, 255]);
    assert_eq!(&bytes[bytes.len() - 4..], &[255, 155, 255, 255]);
}

#[test]
fn batch_convert_is_offered_every_action_that_changes_a_picture() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut auto = AutoActions::default();
    auto.load(None);
    let names = |auto: &AutoActions| -> Vec<String> {
        offered(auto).into_iter().map(|one| one.name).collect()
    };
    // All of Sue Paint's own but Reset the View, which is not in a file.
    assert_eq!(names(&auto).len(), auto.sets.len() - 1);
    assert!(!names(&auto).contains(&tr!("auto-reset-the-view")));
    let count = names(&auto).len();
    let mut own = AutoAction::new("Scan", &["filter.brightness", "filter.invert"]);
    own.set_settings(0, "filter:brightness:0.5,0");
    auto.sets.push(own.clone());
    let mut asks = own.clone();
    asks.name = "Asks".into();
    asks.set_dialog(0, true);
    auto.sets.push(asks);
    // The clipboard, the timeline and other files are not a picture's.
    for (name, step) in [
        ("Clipboard", "edit.copy"),
        ("Timeline", "anim.timeline.new"),
        ("File", "file.save"),
    ] {
        auto.sets
            .push(AutoAction::new(name, &["filter.invert", step]));
    }
    own.name = "Off".into();
    own.off = true;
    auto.sets.push(own);
    assert_eq!(names(&auto).last().map(String::as_str), Some("Scan"));
    assert_eq!(names(&auto).len(), count + 1);
    // It does to a picture what its steps do to a layer.
    let pixels = vec![40_u8, 80, 120, 255];
    let mut wanted = pixels.clone();
    let brighter = crate::filters::Filter::BrightnessContrast {
        brightness: 0.5,
        contrast: 0.0,
    };
    for filter in [brighter, crate::filters::Filter::Invert] {
        filter.apply(&mut wanted, 1, 1, None, [0, 0]);
    }
    let made = (offered(&auto).last().unwrap().apply)(tile(1, 1, pixels)).unwrap();
    assert_eq!(made.bytes().unwrap(), wanted);
    assert_ne!(
        made.bytes().unwrap(),
        [215, 175, 135, 255],
        "brightened before it was turned over"
    );
}

#[test]
fn an_action_turns_fills_and_layers_a_picture_file() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let play = |steps: &[&str], picture: RasterTile2D| {
        let mut auto = AutoActions::default();
        auto.load(None);
        auto.sets.push(AutoAction::new("Last", steps));
        (offered(&auto).last().unwrap().apply)(picture)
    };
    let (a, b) = ([10, 20, 30, 255], [40, 50, 60, 255]);
    // Turned, the picture has another size.
    let made = play(&["canvas.rotate_right"], tile(2, 1, [a, b].concat())).unwrap();
    assert_eq!([made.width(), made.height()], [1, 2]);
    assert_eq!(made.bytes().unwrap(), [a, b].concat());
    // A new layer, filled in the drawing color under the art and merged.
    let clear = [0_u8; 4];
    let made = play(
        &[
            "layer.new",
            "edit.fill",
            "layer.move_by.-1",
            "layer.flatten",
        ],
        tile(2, 1, [a, clear].concat()),
    )
    .unwrap();
    assert_eq!(made.bytes().unwrap(), [a, [200, 0, 0, 255]].concat());
    // A step that cannot run says why, and the file is not written.
    let why = play(&["layer.delete", "filter.invert"], tile(1, 1, a.to_vec()));
    assert!(why.is_err(), "{why:?}");
}
