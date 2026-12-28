use super::*;
use crate::doc;
use sue_core::ReversibleTransaction;

#[test]
fn padded_pans_keep_a_fixed_source_grid_and_exact_fractional_coordinates() {
    let size = [1919, 1079];
    let start = Rect::from_min_size(pos2(300.25, 172.5), vec2(1152., 648.));
    let crop = Crop::for_view(size, start, 0.25, 4096, None);
    assert_eq!(crop.step, 4);
    let [width, height] = crop.dimensions();
    assert!(width <= 364 && height <= 205);
    for dx in [1., 12.25, 64., 124.] {
        let shifted = start.translate(vec2(dx, 16.5));
        assert_eq!(Crop::for_view(size, shifted, 0.25, 4096, Some(crop)), crop);
    }
    let shifted = start.translate(vec2(193., 0.));
    let fresh = Crop::for_view(size, shifted, 0.25, 4096, Some(crop));
    assert_ne!(fresh, crop);
    let edge = Rect::from_min_max(pos2(799.25, 440.), pos2(1919., 1079.));
    let last = Crop::for_view(size, edge, 0.25, 4096, Some(fresh));
    assert!(last.uv(edge).max.x < 1.);
    for (sample, viewport) in [(crop, start), (fresh, shifted), (last, edge)] {
        let [x, y, _, _] = sample.bounds;
        assert_eq!((x % sample.step, y % sample.step), (0, 0));
        let [w, h] = sample.dimensions();
        let span = vec2(w as f32, h as f32) * sample.step as f32;
        let uv = sample.uv(viewport);
        for (p, t) in [
            (viewport.min, uv.min),
            (viewport.center(), uv.center()),
            (viewport.max, uv.max),
        ] {
            let recovered = pos2(x as f32, y as f32) + t.to_vec2() * span;
            assert!(recovered.distance(p) < 0.001);
        }
    }
}

#[test]
fn next_issue_centers_the_opening_once_without_overriding_a_later_pan_or_fit() {
    let mut view = View::default();
    let size = Vec2::new(480., 210.);
    view.locate([120., 80.]);
    view.reveal(size, 0.5, 4.);
    assert_eq!(view.zoom, 8.);
    assert_eq!(view.pan, Vec2::new(480., 100.));
    view.pan = Vec2::ZERO;
    view.reveal(size, 0.5, 4.);
    assert_eq!(view.pan, Vec2::ZERO);
    view.zoom(2.);
    view.locate([180., 90.]);
    view.reveal(size, 0.5, 4.);
    assert_eq!(view.zoom, 16.);
    view.locate([120., 80.]);
    view.reset();
    view.reveal(size, 0.5, 4.);
    assert_eq!(view.zoom, 1.);
    assert_eq!(view.pan, Vec2::ZERO);
    view.locate([0., 0.]);
    view.reveal(size, 0.001, 4.);
    assert_eq!(view.zoom, 48.);
}

#[test]
fn display_density_and_device_limits_bound_the_texture() {
    let size = [1920, 1080];
    let window = Rect::from_min_size(Pos2::ZERO, vec2(1920., 1080.));
    let phone = Crop::for_view(size, window, 1. / 6., 4096, None);
    assert_eq!(phone.dimensions(), [320, 180]);
    let dense = Crop::for_view(size, window, 1. / 3., 4096, Some(phone));
    assert_eq!(dense.dimensions(), [640, 360]);
    let small = Rect::from_min_size(pos2(20.5, 2.25), vec2(320., 180.));
    let native = Crop::for_view(size, small, 2., 4096, Some(dense));
    assert_eq!(native.step, 1);
    for side in [32, 64, 256, 1536, 4096] {
        for rect in [window, small] {
            let crop = Crop::for_view(size, rect, 2., side, Some(native));
            assert!(
                crop.dimensions()
                    .iter()
                    .all(|&n| n > 0 && n <= side.min(1536))
            );
            let uv = crop.uv(rect);
            assert!(uv.min.x >= 0. && uv.min.y >= 0. && uv.max.x <= 1. && uv.max.y <= 1.);
        }
    }
}

fn scene(width: u32, height: u32) -> (Arena, Review) {
    let mut arena = Arena::new();
    let (mut make, page) = doc::create(&doc::NewPicture {
        width,
        height,
        paper: None,
        ..Default::default()
    })
    .unwrap();
    make.apply(&mut arena).unwrap();
    anim::new_timeline(&arena, page, 12, 2)
        .apply(&mut arena)
        .unwrap();
    let folder = anim::track_folder(&anim::timeline(&arena, page).unwrap().tracks[0]).unwrap();
    for frame in 0..2 {
        let (mut add, ink) = anim::new_cel(&arena, page, folder, frame).unwrap();
        add.apply(&mut arena).unwrap();
        doc::rewrite(&arena, ink, "Ink", |p, w, h| {
            for y in 0..h {
                let x = ((y * w + 1) * 4) as usize;
                p[x..x + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
            let corner = p.len() - 4;
            p[corner..].copy_from_slice(&[0, 0, 0, 128]);
        })
        .unwrap()
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    }
    let review = Review::new(&arena, page, folder, 0, [255, 0, 0]).unwrap();
    (arena, review)
}

#[test]
fn ink_and_thin_fills_share_samples_without_bleeding_into_the_next_cell() {
    let (arena, review) = scene(17, 9);
    let ink = review.run.drawings()[0].ink;
    let mut marks = Pins::default();
    let id = marks
        .add(Mark { ink, at: [2., 1.] }, [255, 0, 0, 255], None, false)
        .unwrap();
    let drawing = pins::Drawing {
        ink,
        frame: 0,
        name: String::new(),
        repeated: false,
        hits: vec![pins::track::Hit {
            id,
            x: 2.,
            y: 1.,
            score: 1.,
            problem: None,
            open_outline_id: None,
            spans: (0..9).map(|y| [y, 2, 3]).collect(),
        }],
    };
    let key = Key {
        ink,
        time: sue_core::Time::ZERO,
        revision: arena.revision(),
        original: false,
        analyzed: true,
        ready: true,
    };
    let crop = Crop {
        bounds: [0, 0, 17, 9],
        step: 4,
    };
    let proof = image(&arena, key, crop, &drawing, &marks).unwrap();
    assert_eq!(proof.size, [5, 3]);
    // One black line, one red column, and two white columns.
    assert_eq!(proof.pixels[0], Color32::from_rgb(191, 128, 128));
    assert_eq!(proof.pixels[1], Color32::WHITE);
    assert_eq!(proof.pixels[14], Color32::from_gray(127));
    let original = image(
        &arena,
        Key {
            original: true,
            ..key
        },
        crop,
        &drawing,
        &marks,
    )
    .unwrap();
    assert_eq!(original.pixels[0], Color32::from_gray(191));
    let native = image(
        &arena,
        key,
        Crop {
            bounds: [1, 5, 4, 8],
            step: 1,
        },
        &drawing,
        &marks,
    )
    .unwrap();
    assert_eq!(
        &native.pixels[0..3],
        &[Color32::BLACK, Color32::RED, Color32::WHITE]
    );
}

#[test]
fn panning_reuses_the_texture_and_review_feedback_invalidates_it() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    let ctx = egui::Context::default();
    theme.apply(&ctx, None, None);
    let (arena, mut review) = scene(960, 540);
    let mut tick = 0;
    let mut paint = |r: &mut Review, dpi: f32| {
        tick += 1;
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(240., 140.))),
            time: Some(tick as f64 / 60.),
            ..Default::default()
        };
        input
            .viewports
            .entry(input.viewport_id)
            .or_default()
            .native_pixels_per_point = Some(dpi);
        let mut frame = ctx.run_ui(input, |ui| r.preview(ui, &theme, &arena, 135.));
        let (_, _, texture) = r.view.cache.as_ref().unwrap();
        let uploaded = frame.textures_delta.set.contains_key(&texture.id());
        frame.textures_delta.clear();
        uploaded
    };
    review.view.zoom(2.);
    assert!(paint(&mut review, 1.));
    assert!(!paint(&mut review, 1.));
    for x in 1..=16 {
        review.view.pan.x = x as f32;
        assert!(!paint(&mut review, 1.));
    }
    review.view.pan.x = 60.;
    assert!(paint(&mut review, 1.));
    assert!(paint(&mut review, 2.));
    review.place(None, [350., 220.]);
    assert!(review.view.cache.is_none());
    assert!(paint(&mut review, 2.));
    assert!(!review.run.step(&arena).unwrap());
    assert!(paint(&mut review, 2.));
    assert!(review.run.step(&arena).unwrap());
    assert!(paint(&mut review, 2.));
    assert!(!paint(&mut review, 2.));
    review.original = true;
    assert!(paint(&mut review, 2.));
    review.current = 1;
    assert!(paint(&mut review, 2.));
    review.view.reset();
    assert!(review.view.cache.is_none());
    assert!(paint(&mut review, 2.));
}

#[test]
fn dragging_a_mark_after_a_cached_pan_uses_the_live_view() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut rice = sue_rice::RiceSchema::new();
    sue_wm::register_rice(&mut rice).unwrap();
    let theme = Theme::from_rice(&rice);
    let ctx = egui::Context::default();
    theme.apply(&ctx, None, None);
    let (arena, mut review) = scene(640, 360);
    review.view.zoom(2.);
    let mut tick = 0;
    let mut step = |r: &mut Review, events| {
        tick += 1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320., 184.))),
            time: Some(tick as f64 / 60.),
            events,
            ..Default::default()
        };
        ctx.run_ui(input, |ui| r.preview(ui, &theme, &arena, 180.))
            .textures_delta
            .clear();
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        pressed,
        button: egui::PointerButton::Primary,
        modifiers: egui::Modifiers::NONE,
    };
    step(&mut review, vec![]);
    review.view.pan = vec2(12., -6.);
    let start = pos2(172., 84.);
    let end = start + vec2(39., 15.);
    for events in [
        vec![egui::Event::PointerMoved(start)],
        vec![button(start, true)],
        vec![button(start, false)],
        vec![button(start, true)],
        vec![egui::Event::PointerMoved(end)],
        vec![button(end, false)],
    ] {
        step(&mut review, events);
    }
    assert_eq!(review.run.pins().pins.len(), 1);
    let [x, y] = review.run.pins().pins[0].marks[0].at;
    assert!(
        (x - 359.).abs() < 0.01 && (y - 195.).abs() < 0.01,
        "{x}, {y}"
    );
}
