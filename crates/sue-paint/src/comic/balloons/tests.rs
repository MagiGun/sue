use super::*;
use sue_core::ReversibleTransaction;

const SIZE: [u32; 2] = [320, 240];
const BOX: Bounds = [40., 40., 200., 160.];

fn caption(arena: &mut Arena, page: EntityId) -> EntityId {
    let mut words = Lettering::new([120., 100.], [0; 3]);
    words.center = true;
    words.content = "Hi".into();
    words.size = 22.;
    let text = lettering::text_layer(&words, SIZE[0], SIZE[1]).unwrap();
    let id = text.id();
    doc::landed(arena, page, None, text).apply(arena).unwrap();
    id
}

fn scene() -> (Arena, EntityId, SuePaint, EntityId) {
    let mut arena = Arena::new();
    let (mut create, page) = doc::create(&doc::NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        ..Default::default()
    })
    .unwrap();
    create.apply(&mut arena).unwrap();
    let text = caption(&mut arena, page);
    let mut paint = SuePaint::default();
    paint.sync_docs(&arena);
    paint.pick_layers(&arena, &[text], crate::select::Op::Replace);
    (arena, page, paint, text)
}

fn pair(arena: &mut Arena, page: EntityId, text: EntityId) -> Body {
    let shapes = [
        Shape::Ellipse(BOX),
        manga::tail([120., 100.], [180., 200.], 20.),
        Shape::Rounded([232., 30., 302., 120.]),
        Shape::Ellipse([10., 210., 30., 230.]),
    ];
    let pixels = manga::render_balloons(&shapes, SIZE[0], SIZE[1], 3.);
    let raster = RasterTile2D::from_bytes(SIZE[0], SIZE[1], PixelFormat::Rgba8, pixels).unwrap();
    let balloon = Entity::new("Balloon", raster)
        .with_class(manga::BALLOON)
        .with_property(manga::SHAPES, manga::encode_shapes(&shapes))
        .with_property(
            TAILS,
            Value::List(vec![
                Value::Int(-1),
                Value::Int(0),
                Value::Int(-1),
                Value::Int(0),
            ]),
        );
    let body = Body {
        layer: balloon.id(),
        index: 0,
    };
    let spawn = below_words(arena, page, text, balloon);
    body.link(Edit::new("Balloon").then(spawn), text)
        .apply(arena)
        .unwrap();
    body
}

fn words(arena: &Arena, text: EntityId) -> Lettering {
    Lettering::of(arena.get_by_id(text).unwrap()).unwrap()
}

#[test]
fn pairing_requires_one_visible_editable_caption_inside_the_contour_in_this_folder() {
    let (mut arena, page, paint, text) = scene();
    let shape = Shape::Ellipse(BOX);
    assert_eq!(
        paint.enclosed_words(&arena, page, &shape),
        (Some(text), Some(text))
    );
    assert!(!encloses(&shape, [40., 40., 62., 58.]));
    assert!(!encloses(&shape, [-40., 90., 280., 110.]));
    let triangle = Shape::Drawn(vec![[40., 40.], [200., 40.], [40., 160.]]);
    assert!(!encloses(&triangle, [150., 110., 160., 120.]));
    assert!(encloses(&triangle, [50., 60., 70., 70.]));

    let other = caption(&mut arena, page);
    assert_eq!(
        paint.enclosed_words(&arena, page, &shape),
        (Some(text), None)
    );
    SetProperty::new(other, picture::VISIBLE, false)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        paint.enclosed_words(&arena, page, &shape),
        (Some(text), Some(text))
    );
    SetProperty::new(text, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert_eq!(
        paint.enclosed_words(&arena, page, &shape),
        (Some(text), None)
    );
    SetProperty::new(text, picture::LOCKED, false)
        .apply(&mut arena)
        .unwrap();
    SetProperty::new(other, picture::VISIBLE, true)
        .apply(&mut arena)
        .unwrap();
    let (mut folder, id) = doc::new_folder(&arena, page, Some(text), true);
    folder.apply(&mut arena).unwrap();
    assert_eq!(
        paint.enclosed_words(&arena, page, &shape),
        (Some(text), Some(text))
    );
    let body = pair(&mut arena, page, text);
    assert_eq!(doc::folder_of(&arena, body.layer), Some(id));
    assert_eq!(body.words(&arena), Some(text));
    SetProperty::new(id, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    assert!(!editable(&arena, body.layer));
    assert!(!editable(&arena, text));
}

#[test]
fn moving_one_balloon_carries_its_own_lettering_and_both_kinds_of_tail_in_one_edit() {
    let (mut arena, page, paint, text) = scene();
    let body = pair(&mut arena, page, text);
    let before = world_shapes(&arena, body.layer);
    let bytes = |a: &Arena| {
        doc::raster(a, body.layer)
            .unwrap()
            .bytes()
            .unwrap()
            .to_vec()
    };
    let pixels = bytes(&arena);
    assert_eq!(paint.balloon_at(&arena, [120., 100.]), Some((body, BOX)));
    assert!(paint.balloon_at(&arena, [44., 44.]).is_none());
    assert!(paint.balloon_at(&arena, [20., 220.]).is_none());
    let mut drag = paint
        .balloon_drag_at(&arena, text, Pos2::new(70., 100.), 6., false)
        .unwrap();
    drag.to(Pos2::new(80., 105.));
    let mut edit = drag.edit(&arena, SIZE).unwrap();
    edit.apply(&mut arena).unwrap();
    let mut expected = before.clone();
    for index in [0, 1, 3] {
        expected[index] = expected[index].moved([10., 5.]);
    }
    assert_eq!(world_shapes(&arena, body.layer), expected);
    assert_eq!(words(&arena, text).at, [130., 105.]);
    assert!(bytes(&arena) != pixels);
    edit.revert(&mut arena).unwrap();
    assert_eq!(words(&arena, text).at, [120., 100.]);
    assert_eq!(world_shapes(&arena, body.layer), before);
    assert!(bytes(&arena) == pixels);
    assert_eq!(body.words(&arena), Some(text));

    // A locked caption blocks a group drag, but a tail-only edit can
    // still move the point without altering the caption.
    SetProperty::new(text, picture::LOCKED, true)
        .apply(&mut arena)
        .unwrap();
    let start = |p| paint.balloon_drag_at(&arena, text, p, 6., false).unwrap();
    let mut drag = start(Pos2::new(70., 100.));
    drag.to(Pos2::new(80., 105.));
    assert!(drag.edit(&arena, SIZE).is_err());
    let mut tip = start(Pos2::new(180., 200.));
    tip.to(Pos2::new(160., 170.));
    let mut edit = tip.edit(&arena, SIZE).unwrap();
    edit.apply(&mut arena).unwrap();
    let mut expected = before.clone();
    let Shape::Tail([_, _, tip]) = &mut expected[1] else {
        panic!()
    };
    *tip = [160., 170.];
    assert_eq!(world_shapes(&arena, body.layer), expected);
    assert_eq!(words(&arena, text).at, [120., 100.]);
    edit.revert(&mut arena).unwrap();
    assert!(bytes(&arena) == pixels);
}

#[test]
fn resizing_keeps_the_font_and_dragging_words_alone_leaves_the_outline_intact() {
    let (mut arena, page, paint, text) = scene();
    let body = pair(&mut arena, page, text);
    let mut resize = paint
        .balloon_drag_at(&arena, body.layer, Pos2::new(200., 160.), 6., false)
        .unwrap();
    resize.to(Pos2::new(240., 190.));
    let mut edit = resize.edit(&arena, SIZE).unwrap();
    edit.apply(&mut arena).unwrap();
    assert_eq!(
        world_shapes(&arena, body.layer)[0],
        Shape::Ellipse([40., 40., 240., 190.])
    );
    assert_eq!(words(&arena, text).size, 22.);
    assert!((words(&arena, text).at[0] - 140.).abs() < 3.);
    edit.revert(&mut arena).unwrap();

    let before = world_shapes(&arena, body.layer);
    let [left, top, right, bottom] = word_box(arena.get_by_id(text).unwrap()).unwrap();
    let at = Pos2::new((left + right) * 0.5, (top + bottom) * 0.5);
    let mut drag = paint
        .balloon_drag_at(&arena, body.layer, at, 6., true)
        .unwrap();
    drag.to(at + egui::vec2(10., 1.));
    drag.edit(&arena, SIZE).unwrap().apply(&mut arena).unwrap();
    assert_eq!(world_shapes(&arena, body.layer), before);
    assert_eq!(words(&arena, text).at, [130., 100.]);
    let (mut folder, _) = doc::new_folder(&arena, page, Some(text), true);
    folder.apply(&mut arena).unwrap();
    assert_eq!(body.words(&arena), None);
    // A balloon that shows is found from any folder.
    assert_eq!(paint.balloon_at(&arena, [120., 100.]), Some((body, BOX)));
    folder.revert(&mut arena).unwrap();
    assert_eq!(body.words(&arena), Some(text));
}
