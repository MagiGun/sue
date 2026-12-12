//! The brush model against files: a preset with something in every field
//! saves and loads as it is, alone and as a brush set in a project.

use sue_core::txn::{SetExtension, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, Relation, SueFile, UndoStack};
use sue_model::brush::{
    AntiAlias, Binding, ColorJitter, EngineKind, InputSettings, Mixing, Pick, PictureRef, Spacing,
    Taper, TaperMode, Texture, TextureMode, TextureSource, TipSource, input, param,
};
use sue_model::{BlendMode, BrushPreset, Response, class};

/// A preset with something in every field, a parameter
/// and an input of a feature no build has, and a brush picture of each
/// kind.
fn fixture() -> BrushPreset {
    let mut preset = BrushPreset::new("Dry bristle");
    preset.id = "fixture.dry_bristle".to_owned();
    preset.group = "Paint".to_owned();
    preset.notes = "Leans, drags and breaks up.".to_owned();
    preset.engine = EngineKind::Dab;
    preset.tip = TipSource::Images {
        pictures: vec![
            PictureRef::Hash([7; 32]),
            PictureRef::Named("Bristle".to_owned()),
        ],
        pick: Pick::Sequence,
        keep_colors: true,
    };
    preset
        .set(param::SIZE, 42.5)
        .set(param::OPACITY, 0.8)
        .set(param::FLOW, 0.5)
        .set(param::DENSITY, 0.9)
        .set(param::HARDNESS, 0.7)
        .set(param::ASPECT, 0.4)
        .set(param::ANGLE, 30.0)
        .set(param::SPACING, 3.0)
        .set(param::SCATTER, 0.25)
        .set(param::TEXTURE_STRENGTH, 0.6)
        .set("vendor.bristles", 12.0);
    preset.spacing = Spacing::Fixed;
    preset.antialias = AntiAlias::Strong;
    preset.min_width = 1.0;
    preset.size_on_screen = true;
    preset.texture = Some(Texture {
        source: TextureSource::Picture([9; 32]),
        scale: 2.0,
        rotation: 30.0,
        mode: TextureMode::Subtract,
    });
    preset.dynamics = vec![
        Binding::new(param::SIZE, input::PRESSURE)
            .range(0.15, 1.0)
            .curve(Response::new(&[[0.0, 0.05], [0.4, 0.2], [1.0, 1.0]])),
        Binding::new(param::ANGLE, input::TILT_DIRECTION)
            .range(0.0, 360.0)
            .added(),
        Binding::new(param::HARDNESS, input::SPEED).range(1.0, 0.5),
        Binding::new("vendor.bristles", "vendor.barrel_button").switched(false),
    ];
    preset.taper = Taper {
        start: 20.0,
        end: 35.0,
        mode: TaperMode::Percent,
        size: false,
        opacity: true,
        by_speed: true,
    };
    preset.color = ColorJitter {
        tip: true,
        hue: 0.1,
        saturation: 0.2,
        luminosity: 0.3,
        sub: 0.4,
        stroke: true,
        stroke_hue: 0.5,
        stroke_saturation: 0.6,
        stroke_luminosity: 0.7,
    };
    preset.mix = Some(Mixing {
        amount: 0.6,
        load: 0.5,
        pull: 0.25,
        blur: 0.125,
    });
    preset.blend = BlendMode::Multiply;
    preset.erase = true;
    preset.build_up = true;
    preset.input = InputSettings {
        stabilization: 15,
        by_speed: true,
        post_correction: 4,
        flick: true,
        smart_shape: true,
    };
    preset
        .extra
        .push(("vendor.fibre".to_owned(), vec![0, 1, 2, 255]));
    preset
}

/// The second brush of `brushes-v1.sue`: a plain pen that leaves every
/// parameter at its default.
fn plain_pen() -> BrushPreset {
    let mut preset = BrushPreset::new("Plain pen");
    preset.id = "fixture.plain_pen".to_owned();
    preset.dynamics = vec![Binding::new(param::SIZE, input::PRESSURE).range(0.15, 1.0)];
    preset
}

const SET: EntityId = EntityId::from_u128(0x0b5e_0000_0000_4000_8000_0000_0000_0001);
const FIRST: EntityId = EntityId::from_u128(0x0b5e_0000_0000_4000_8000_0000_0000_0002);
const SECOND: EntityId = EntityId::from_u128(0x0b5e_0000_0000_4000_8000_0000_0000_0003);

/// A brush set with two brushes.
fn brush_set() -> Arena {
    let mut arena = Arena::new();
    arena
        .insert_keep_id(Entity::empty("Fixture brushes", class::FOLDER).with_id(SET))
        .unwrap();
    for (id, preset) in [(FIRST, fixture()), (SECOND, plain_pen())] {
        let entity = Entity::empty(preset.name.clone(), class::BRUSH)
            .with_id(id)
            .with_ext(preset);
        arena.insert_keep_id(entity).unwrap();
        let order = arena.relations().next_order(SET, CHILD);
        arena
            .relate(Relation::new(SET, CHILD, id).ordered(order))
            .unwrap();
    }
    arena
}

/// `true` if both arenas hold the same entities under the same ids.
fn same(a: &Arena, b: &Arena) -> bool {
    a.len() == b.len()
        && a.iter()
            .all(|(_, entity)| b.get_by_id(entity.id()).ok() == Some(entity))
}

#[test]
fn a_brush_saves_and_loads_as_it_is() {
    let bytes = fixture().to_bytes();
    assert_eq!(bytes[0], 1, "it leads with its format");
    let preset = BrushPreset::from_bytes(&bytes).expect("the brush reads");
    assert_eq!(preset, fixture());
    // Its unknown field came through, and comes through again.
    assert_eq!(preset.extra("vendor.fibre"), Some(&[0, 1, 2, 255][..]));
    let again = BrushPreset::from_bytes(&preset.to_bytes()).unwrap();
    assert_eq!(again, preset);
}

#[test]
fn a_brush_set_saves_and_loads_from_its_project() {
    let mut written = SueFile::new();
    written.set_arena(&brush_set());
    let file = SueFile::from_bytes(&written.to_bytes()).expect("a project reads");
    let arena = file.arena(&sue_model::registry()).expect("its arena reads");
    assert!(same(&arena, &brush_set()));
    assert_eq!(arena.relations().children(SET), vec![FIRST, SECOND]);
    let brushes: Vec<&BrushPreset> = arena
        .relations()
        .children(SET)
        .into_iter()
        .map(|id| {
            let entity = arena.get_by_id(id).unwrap();
            assert_eq!(entity.class(), class::BRUSH);
            entity.ext::<BrushPreset>().expect("a brush, not bytes")
        })
        .collect();
    assert_eq!(brushes, vec![&fixture(), &plain_pen()]);

    // Saved and loaded again it is the same, ids and all.
    let mut saved = SueFile::new();
    saved.set_arena(&arena);
    let again = SueFile::from_bytes(&saved.to_bytes())
        .unwrap()
        .arena(&sue_model::registry())
        .unwrap();
    assert!(same(&again, &arena));

    // A build without the brush model keeps the brushes byte for byte.
    let blind = file.arena(&sue_core::ComponentRegistry::new()).unwrap();
    let mut kept = SueFile::new();
    kept.set_arena(&blind);
    let mut known = SueFile::new();
    known.set_arena(&arena);
    assert_eq!(kept.to_bytes(), known.to_bytes());
}

#[test]
fn brush_edits_undo_and_redo_exactly() {
    let mut arena = Arena::new();
    let mut stack = UndoStack::new();
    let empty = arena.clone();

    // A new brush.
    let entity = Entity::empty("Plain pen", class::BRUSH).with_ext(plain_pen());
    let id = entity.id();
    stack.apply(&mut arena, SpawnEntity::new(entity)).unwrap();
    let made = arena.clone();
    assert_eq!(
        arena.get_by_id(id).unwrap().ext::<BrushPreset>(),
        Some(&plain_pen())
    );

    // Edited: a size, a second binding and a texture.
    let mut edited = plain_pen();
    edited.set(param::SIZE, 30.0);
    edited
        .dynamics
        .push(Binding::new(param::OPACITY, input::TILT).range(0.5, 1.0));
    edited.texture = Some(Texture::new(TextureSource::Grain));
    stack
        .apply(&mut arena, SetExtension::set(id, edited.clone()))
        .unwrap();
    let changed = arena.clone();
    assert_eq!(
        arena.get_by_id(id).unwrap().ext::<BrushPreset>(),
        Some(&edited)
    );
    assert!(!same(&changed, &made));

    // The brush taken off the entity.
    stack
        .apply(&mut arena, SetExtension::remove(id, "sue.brush"))
        .unwrap();
    let bare = arena.clone();
    assert_eq!(arena.get_by_id(id).unwrap().ext::<BrushPreset>(), None);

    for before in [&changed, &made, &empty] {
        assert!(stack.undo(&mut arena).unwrap());
        assert!(same(&arena, before));
    }
    assert!(!stack.undo(&mut arena).unwrap());
    for after in [&made, &changed, &bare] {
        assert!(stack.redo(&mut arena).unwrap());
        assert!(same(&arena, after));
    }
    assert!(!stack.redo(&mut arena).unwrap());
    assert_eq!(arena.get_by_id(id).unwrap().id(), id);
}
