//! Exercise the same previews and button targets used with touch and mouse.
use super::super::p81_figures::click_at;
use super::*;
use sue_paint::figure::{Body, Pose};

fn wait(paint: &mut PaintDriver, label: &str) {
    let start = Instant::now();
    while paint.rect_of(label).is_none() {
        paint.step(Vec::new());
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "{label} missing, saw {:?}",
            paint.texts
        );
        std::thread::sleep(Duration::from_millis(6));
    }
    paint.settle(3);
}

fn tap(paint: &mut PaintDriver, key: &str) {
    let at = sue_paint::shown_buttons(&paint.ctx)
        .iter()
        .find(|(id, _)| id == key)
        .unwrap_or_else(|| panic!("missing {key}, saw {:?}", paint.texts))
        .1
        .center();
    click_at(paint, at);
}

fn new_figure(tag: &str) -> (PaintDriver, sue_core::EntityId) {
    let (runtime, root) = runtime(tag);
    last_canvas(&root, 224, 256);
    let mut paint = PaintDriver::with(runtime, root);
    let layer = new_3d(&mut paint, "layer.new.figure");
    (paint, layer)
}

#[test]
fn pose_browser_selection_and_orbit_are_previews_then_apply_one_edit() {
    let (mut paint, layer) = new_figure("pose-library");
    let before = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let choose = |paint: &mut PaintDriver| {
        paint.command("figure.library");
        paint.settle(7);
        tap(paint, "mark.poses.entry.3");
        wait(paint, "Apply pose");
        tap(paint, "mark.poses.orbit");
        assert_eq!(depth, paint.runtime.engine.history.depth());
        assert!(arena_bytes(paint) == before);
    };
    choose(&mut paint);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
    let old = Pose::of(model(&paint, layer));
    one_step(
        &mut paint,
        layer,
        "choose a running pose",
        |paint| {
            choose(paint);
            paint.click_text("Apply pose");
            paint.settle(5);
        },
        |paint| assert_ne!(Pose::of(model(paint, layer)), old),
    );
}

#[test]
fn a_scrubbed_motion_commits_the_displayed_frame_and_ignores_a_late_reply() {
    let (mut paint, layer) = new_figure("pose-bvh");
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/sue-picture/tests/fixtures/gesture.bvh");
    let base = Pose::of(model(&paint, layer));
    let body = Body::of(model(&paint, layer));
    let clip = sue_paint::figure::bvh::parse(&sue_platform::fs::read(&file).unwrap()).unwrap();
    let expected = clip.sample(11, &base, &body, true).unwrap();
    let before = arena_bytes(&paint);
    one_step(
        &mut paint,
        layer,
        "an imported pose",
        |paint| {
            paint.command("figure.motion");
            paint.settle(3);
            assert!(paint.runtime.answer_pick(&file, &mut NoTextures, paint.now));
            wait(paint, "1 of 31");
            for _ in 0..11 {
                tap(paint, "mark.poses.forward");
            }
            wait(paint, "12 of 31");
            wait(paint, "Apply pose");
            assert!(arena_bytes(paint) == before);
            paint.click_text("Apply pose");
            paint.settle(6);
        },
        |paint| assert_eq!(Pose::of(model(paint, layer)), expected),
    );
    paint.command("figure.motion");
    paint.settle(3);
    paint.command("layer.new.figure");
    paint.settle(4);
    let now = arena_bytes(&paint);
    assert!(paint.runtime.answer_pick(&file, &mut NoTextures, paint.now));
    paint.settle(8);
    assert!(arena_bytes(&paint) == now);
    assert!(paint.rect_of("gesture.bvh").is_none());
}

#[test]
fn a_whole_motion_goes_on_the_timeline_in_one_step() {
    use sue_core::Time;
    use sue_paint::anim::{self, motion::figure as actor};
    let (mut paint, layer) = new_figure("pose-motion-timeline");
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/sue-picture/tests/fixtures/gesture.bvh");
    let clip = sue_paint::figure::bvh::open(&sue_platform::fs::read(&file).unwrap()).unwrap();
    // Without a timeline there is nowhere to put it.
    let open = |paint: &mut PaintDriver| {
        paint.command("figure.motion");
        paint.settle(3);
        assert!(paint.runtime.answer_pick(&file, &mut NoTextures, paint.now));
        wait(paint, "Put on Timeline");
    };
    open(&mut paint);
    let before = arena_bytes(&paint);
    tap(&mut paint, "mark.poses.put");
    paint.settle(3);
    assert!(arena_bytes(&paint) == before);
    paint.click_text("Cancel");
    paint.settle(3);
    paint.new_timeline();
    paint.settle(3);

    let base = Pose::of(model(&paint, layer));
    let body = Body::of(model(&paint, layer));
    let depth = paint.runtime.engine.history.depth();
    let before = arena_bytes(&paint);
    open(&mut paint);
    tap(&mut paint, "mark.poses.put");
    paint.settle(5);
    assert!(paint.rect_of("Put on Timeline").is_none(), "it closes");
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let arena = &paint.runtime.engine.world.arena;
    let picture = super::super::paint_anim::open_picture(&paint);
    let rate = anim::timeline(arena, picture).unwrap().rate;
    let last = (0..anim::length(arena, picture))
        .take_while(|frame| Time::from_frames(i64::from(*frame), rate).seconds() < clip.duration())
        .last()
        .unwrap();
    assert!(last > 4, "{last}");
    for frame in [0, last / 2, last] {
        let time = Time::from_frames(i64::from(frame), rate);
        let now = actor::sample(arena, layer, time).unwrap();
        let wanted = clip.frame_at(time.seconds());
        // As Apply pose has it, but for whole turns.
        let pose = clip.sample(wanted, &base, &body, false).unwrap();
        for (now, pose) in now.pose.0.iter().flatten().zip(pose.0.iter().flatten()) {
            let off = (now - pose).rem_euclid(360.);
            assert!(off.min(360. - off) < 0.6, "frame {frame}: {now} {pose}");
        }
        let by = clip.root_delta(wanted, &body).unwrap_or_default();
        for (i, by) in by.into_iter().enumerate() {
            let off = now.place.position[i] - body.place.position[i] - by;
            assert!(off.abs() < 1e-3, "frame {frame}: {off}");
        }
    }
    paint.command("edit.undo");
    paint.settle(4);
    assert!(arena_bytes(&paint) == before);
}

#[test]
fn all_sides_view_browses_without_writes_then_records_exactly_one_camera() {
    let (mut paint, layer) = new_figure("pose-views");
    let original = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    let old_camera = |paint: &PaintDriver| {
        sue_paint::three::View3D::of(paint.runtime.engine.world.arena.get_by_id(layer).unwrap())
    };
    let original_view = old_camera(&paint);
    let pose = Pose::of(model(&paint, layer));
    let review = |paint: &mut PaintDriver| {
        paint.command("figure.views");
        paint.settle(5);
        let start = Instant::now();
        while !sue_paint::shown_buttons(&paint.ctx)
            .iter()
            .any(|(name, _)| name == "mark.views.ready")
        {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "views missing {:?}",
                paint.texts
            );
            paint.step(Vec::new());
            std::thread::sleep(Duration::from_millis(5));
        }
        paint.step(vec![key(egui::Key::Num3, egui::Modifiers::NONE)]);
        paint.settle(3);
        wait(paint, "Use as Camera");
        assert_eq!(depth, paint.runtime.engine.history.depth());
        assert!(arena_bytes(paint) == original);
    };
    review(&mut paint);
    paint.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    paint.settle(3);
    assert!(arena_bytes(&paint) == original);
    one_step(
        &mut paint,
        layer,
        "side camera",
        |paint| {
            review(paint);
            paint.click_text("Use as Camera");
            let start = Instant::now();
            while paint.runtime.engine.history.depth() == depth {
                assert!(
                    start.elapsed() < Duration::from_secs(12),
                    "camera render {:?}",
                    paint.texts
                );
                paint.step(Vec::new());
                std::thread::sleep(Duration::from_millis(5));
            }
            paint.settle(4);
        },
        |paint| {
            assert_ne!(old_camera(paint), original_view);
            assert_eq!(Pose::of(model(paint, layer)), pose);
        },
    );
}

#[test]
fn a_painted_model_exports_editable_maps_without_changing_the_scene() {
    let (mut paint, layer) = imported_square("paint-3d-texture-maps");
    click_control(&mut paint, "Paint on model");
    let at = |xy| super::super::p81_figures::on_screen(&paint, layer, xy);
    let a = at([-0.12, 0.48, 0.]);
    let b = at([0.10, 0.52, 0.]);
    paint.drag(a, b, egui::PointerButton::Primary);
    paint.settle(6);
    assert!(sue_paint::three::paint::has_paint(
        &paint.runtime.engine.world.arena,
        model(&paint, layer).id()
    ));
    let original = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("file.export.textures");
    paint.settle(3);
    let path = paint.root.join("Surface");
    assert!(paint.runtime.answer_pick(&path, &mut NoTextures, paint.now));
    let archive = path.with_extension("zip");
    let start = Instant::now();
    // Transfers opens the destination before streaming the textures.
    // Wait for the ZIP end record, then validate all entries normally.
    let bytes = loop {
        if let Ok(bytes) = std::fs::read(&archive)
            && bytes.len() >= 22
            && bytes[bytes.len() - 22..].starts_with(b"PK\x05\x06")
        {
            break bytes;
        }
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "texture export failed: {:?}",
            paint.texts
        );
        paint.step(Vec::new());
        std::thread::sleep(Duration::from_millis(10));
    };
    paint.settle(4);
    let entries = sue_io::zip::read_zip(&bytes).unwrap();
    assert!(entries.iter().any(|e| e.0 == "Materials.json"));
    for file in ["Color.png", "UV.png", "Base.png", "Paint.png"] {
        let data = &entries
            .iter()
            .find(|e| e.0.ends_with(&format!("/{file}")))
            .unwrap_or_else(|| panic!("missing {file}"))
            .1;
        assert!(sue_io::decode_png(data).is_ok());
    }
    assert!(arena_bytes(&paint) == original);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
}
