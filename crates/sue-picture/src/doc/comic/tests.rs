use sue_core::{Entity, ReversibleTransaction, UndoStack};

use super::*;
use crate::doc::{NewPicture, create, landed, new_folder, resample};
use crate::manga::draw::whole;
use crate::manga::{rectangle, tail};

const SIZE: [u32; 2] = [1400, 1100];

fn page(deep: bool) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let (mut edit, picture) = create(&NewPicture {
        width: SIZE[0],
        height: SIZE[1],
        paper: Some(sue_core::Color::srgb8(223, 198, 156)),
        deep,
        ..NewPicture::default()
    })
    .unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, picture)
}

fn add(arena: &mut Arena, picture: EntityId, layer: Entity) -> EntityId {
    let id = layer.id();
    landed(arena, picture, None, layer).apply(arena).unwrap();
    id
}

fn line(width: f32) -> Style {
    Style {
        width,
        color: [0; 3],
        edge: 1.0,
    }
}

/// Applies `edit`, then takes it back and does it again, and has the
/// pixels of `layers` compared each time.
fn there_and_back(arena: &mut Arena, edit: Edit, layers: &[EntityId]) {
    let pixels = |arena: &Arena| -> Vec<_> {
        let of = |id: &EntityId| raster(arena, *id).unwrap().samples16().unwrap();
        layers.iter().map(of).collect()
    };
    let mut history = UndoStack::new();
    let before = pixels(arena);
    history.apply(arena, edit).unwrap();
    let after = pixels(arena);
    assert!(before != after, "the edit changes something");
    history.undo(arena).unwrap();
    assert!(pixels(arena) == before, "undo is exact");
    history.redo(arena).unwrap();
    assert!(pixels(arena) == after, "redo is exact");
}

#[test]
fn panels_are_drawn_again_as_a_whole_page_would_be() {
    let (mut arena, picture) = page(false);
    let mut panels = vec![
        rectangle([60.5, 60.0], [660.0, 1040.0]),
        rectangle([700.0, 60.0], [1340.0, 1040.0]),
    ];
    let made = frame_raster(&arena, picture, &panels, line(6.0)).unwrap();
    let layer = Entity::new("Frame", made)
        .with_class(manga::FRAME)
        .with_property(manga::PANELS, manga::encode_panels(&panels))
        .with_property(manga::BORDER, 6.0);
    let layer = add(&mut arena, picture, layer);
    let whole = |arena: &Arena, panels: &[Panel], styles: &[Style]| {
        let frames = Frames {
            panels,
            styles,
            paper: Some([223, 198, 156]),
        };
        assert_eq!(
            raster(arena, layer).unwrap().bytes().unwrap(),
            whole(&frames, SIZE)
        );
    };
    let mut styles = vec![line(6.0); 2];
    whole(&arena, &panels, &styles);

    panels[0][2] = [520.0, 980.0];
    let edit = set_frames(&arena, layer, &panels, &styles, "Move", None).unwrap();
    there_and_back(&mut arena, edit, &[layer]);
    whole(&arena, &panels, &styles);
    assert_eq!(self::panels(&arena, layer).unwrap(), panels);

    styles[1].color = [200, 30, 40];
    let edit = set_frames(&arena, layer, &panels, &styles, "Color", None).unwrap();
    there_and_back(&mut arena, edit, &[layer]);
    whole(&arena, &panels, &styles);
    // Twice as large, every line is twice as wide.
    let mut larger = resample(&arena, picture, [SIZE[0] * 2, SIZE[1] * 2], 350.0).unwrap();
    larger.apply(&mut arena).unwrap();
    let kept = style::read(arena.get_by_id(layer).unwrap(), 2);
    assert_eq!(
        kept.iter().map(|style| style.width).collect::<Vec<_>>(),
        [12.0, 12.0]
    );
    assert_eq!(kept[1].color, [200, 30, 40]);
}

/// `samples` of a whole page as a layer keeps them: one value in 257 comes
/// back one step lower.
fn kept(format: PixelFormat, samples: &[u16]) -> Vec<u16> {
    let raster = RasterTile2D::from_samples16(SIZE[0], SIZE[1], format, samples);
    raster.unwrap().samples16().unwrap()
}

#[test]
fn a_frame_folder_keeps_its_line_and_mask_together_at_16_bits() {
    let (mut arena, picture) = page(true);
    let panels = vec![vec![
        [80.0, 90.0],
        [1300.0, 60.5],
        [1210.0, 1010.0],
        [90.0, 930.0],
    ]];
    let [ink, cover] = frame_folder_rasters(&arena, picture, &panels, line(5.0)).unwrap();
    assert!(ink.is_deep() && cover.is_deep());
    let (mut edit, folder) = new_folder(&arena, picture, None, true);
    edit.apply(&mut arena).unwrap();
    SetProperty::new(folder, manga::FRAME_FOLDER, true)
        .apply(&mut arena)
        .unwrap();
    let layer = Entity::new("Frame", ink)
        .with_class(manga::FRAME)
        .with_property(manga::PANELS, manga::encode_panels(&panels))
        .with_property(manga::BORDER, 5.0);
    let layer = add(&mut arena, picture, layer);
    let mask = Entity::new("Mask", cover).with_class(crate::doc::MASK_CLASS);
    let mask_id = mask.id();
    let mask = sue_core::txn::SpawnEntity::new(mask).with_relation(sue_core::Relation::new(
        folder,
        crate::doc::MASK,
        mask_id,
    ));
    let member = sue_core::Relation::new(folder, crate::doc::MEMBER, layer);
    Edit::new("Folder")
        .then(mask)
        .then(sue_core::txn::Relate::new(member))
        .apply(&mut arena)
        .unwrap();

    let halves = manga::divide(&panels, [700.0, 20.0], [640.0, 1080.0], 20.0).unwrap();
    let (copy, ids) =
        copy_frame_folder(&arena, picture, layer, "Frame 2".to_owned(), true).unwrap();
    let first = set_frames(&arena, layer, &halves[..1], &[line(5.0)], "Cut", None).unwrap();
    let second = set_frames(&arena, layer, &halves[1..], &[line(5.0)], "Cut", Some(ids)).unwrap();
    let cut = copy.then(second).then(first);
    there_and_back(&mut arena, cut, &[layer, mask_id]);
    for (panel, [layer, mask]) in halves.iter().zip([[layer, mask_id], ids]) {
        let frames = Frames {
            panels: std::slice::from_ref(panel),
            styles: &[line(5.0)],
            paper: None,
        };
        let all = [0, 0, SIZE[0], SIZE[1]];
        let samples = |id| raster(&arena, id).unwrap().samples16().unwrap();
        assert!(samples(layer) == kept(PixelFormat::Rgba8, &frames.each(all)));
        assert!(samples(mask) == kept(PixelFormat::Gray8, &Cover(frames).each(all)));
        assert!(samples(mask).iter().any(|value| value % 257 != 0));
    }
}

#[test]
fn a_moved_balloon_keeps_only_what_lies_round_it() {
    for deep in [false, true] {
        let (mut arena, picture) = page(deep);
        let style = BalloonStyle {
            line: [20, 30, 120],
            fill: [255, 250, 220],
        };
        let mut shapes = vec![
            Shape::Ellipse([40.0, 40.0, 240.0, 170.0]),
            tail([140.0, 120.0], [200.0, 230.0], 30.0),
            Shape::Cloud([900.0, 700.0, 1200.0, 940.0]),
        ];
        let made = balloon_raster(&arena, picture, &shapes, 3.0, style).unwrap();
        let mut layer = Entity::new("Balloon", made)
            .with_class(manga::BALLOON)
            .with_property(manga::SHAPES, manga::encode_shapes(&shapes))
            .with_property(manga::LINE, 3.0);
        for (key, value) in style.properties() {
            layer = layer.with_property(key, value);
        }
        let layer = add(&mut arena, picture, layer);
        for shape in &mut shapes[..2] {
            *shape = shape.moved([90.0, 15.0]);
        }
        // Kept to the whole pixel.
        let shapes = manga::decode_shapes(&manga::encode_shapes(&shapes));
        let edit = set_balloons(&arena, layer, &shapes, "Move").unwrap();
        let page = SIZE[0] as usize * SIZE[1] as usize * 4;
        assert!(edit.held() < page / 2, "{} of {page}", edit.held());
        there_and_back(&mut arena, edit, &[layer]);
        assert_eq!(balloons(&arena, layer), shapes);
        let all = Balloons {
            shapes: &shapes,
            line: 3.0,
            style,
        };
        let made = raster(&arena, layer).unwrap();
        assert_eq!(made.is_deep(), deep);
        let all_over = [0, 0, SIZE[0], SIZE[1]];
        if deep {
            let samples = kept(PixelFormat::Rgba8, &all.each(all_over));
            assert!(made.samples16().unwrap() == samples);
        } else {
            assert!(made.bytes().unwrap() == all.each::<u8>(all_over));
        }
    }
}
