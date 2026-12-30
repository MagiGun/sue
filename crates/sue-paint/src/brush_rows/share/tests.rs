use super::*;
use crate::brush::{TipShape, register_shape};
use crate::brush_rows::preset_rows_of;
use crate::canvas::engine::brush_of;
use crate::tools::Toolbox;
use sue_brush::paint::wet::{MixingSpace, SplitLoad};
use sue_brush::paint::{DualBrush, TextureChoice};
use sue_brush::texture::{DryMedium, TextureSettings};
use sue_core::{EntityId, PixelFormat, RasterTile2D};

fn sample(sub: &SubTool) -> RasterTile2D {
    let brush = brush_of(sub, false, false).unwrap();
    let mut line =
        crate::vector::figure_engine_line(&[[5., 18.], [45., 18.]], sub.tip, [[0.; 3]; 2], false);
    let engine = line.engine.as_mut().unwrap();
    engine.brush_hash = brush.hash();
    engine.brush = Some(Arc::new(brush));
    let mut tile = RasterTile2D::new(50, 36, PixelFormat::Rgba8).unwrap();
    line.paint(&mut tile);
    tile
}

fn stamp(name: &str, rgba: [u8; 4]) -> u32 {
    register_shape(TipShape::from_imported_rgba(name, &rgba.repeat(4), 2, 2).unwrap())
}

fn find<'a>(tools: &'a Toolbox, name: &str) -> Option<&'a SubTool> {
    tools
        .slots()
        .iter()
        .flat_map(|slot| slot.subs())
        .find(|sub| sub.name == name)
}

#[test]
fn shared_brush_art_and_order_replay_on_a_fresh_profile() {
    let unique = EntityId::new().to_string();
    let first = stamp(&unique, [255, 40, 30, 255]);
    let second = stamp(&format!("{unique} B"), [20, 30, 230, 176]);
    let mut sub = SubTool::new(
        Tool::Brush,
        "Exchange stamps",
        0,
        Tip {
            shape: first,
            keep_colors: true,
            size: 15.,
            grain: 0.6,
            ..Default::default()
        },
    );
    let mut rows = preset_rows_of(&sub);
    rows.tips = vec![second, first, second];
    rows.thickness = 0.6;
    sub.brush_rows.preset = Some(rows);
    let paper =
        crate::material_props::register_paper(&unique, &[0, 0, 0, 73, 0, 0, 0, 247], 2, 1).unwrap();
    sub.behaviours = Some(Behaviours {
        texture: Some(TextureChoice {
            paper: PaperChoice::Picture(paper),
            settings: TextureSettings::default(),
        }),
        dual: Some(DualBrush {
            pictures: vec![paper],
            ..Default::default()
        }),
        dry_medium: Some(DryMedium::Charcoal),
        ..Default::default()
    });
    let expected = sample(&sub);
    let expected_brush = brush_of(&sub, false, false).unwrap();
    let expected_eraser = brush_of(&sub, true, false).unwrap();
    let mut other = sub.clone();
    other.name = "Other shared stamp".into();
    other.tool = Tool::Pencil;
    let bytes = export(&[sub, other]).unwrap();
    // Replace both source shapes and the material the source profile
    // referenced, forcing installation to use only the packaged samples.
    stamp(&unique, [0, 0, 0, 255]);
    stamp(&format!("{unique} B"), [0, 0, 0, 255]);
    crate::material_props::register_paper(&unique, &[0, 0, 0, 255], 1, 1).unwrap();
    let package = inspect(&bytes).unwrap();
    assert_eq!(package.art.len(), 3);
    assert_eq!(package.rows[1].tool, Tool::Pencil);
    let folder = std::env::temp_dir().join(format!("sue-brush-{unique}"));
    {
        let mut tools = Toolbox::default();
        let mut shelf = Shelf::default();
        let report = shelf.add(Some(&folder), &mut tools, &package).unwrap();
        assert_eq!(
            report,
            Installed {
                added: 2,
                saved: true,
                ..Default::default()
            }
        );
        let again = shelf.add(Some(&folder), &mut tools, &package).unwrap();
        assert_eq!((again.added, again.skipped), (0, 2));
        let a = find(&tools, "Exchange stamps").unwrap();
        let b = find(&tools, "Other shared stamp").unwrap();
        assert!(export(&[a.clone(), b.clone()]).unwrap() == bytes);
        assert_eq!(tips_of(a), tips_of(b));
        assert_eq!(tips_of(a)[0], tips_of(a)[2]);
        assert_ne!(tips_of(a)[0], tips_of(a)[1]);
    }
    let mut profile = Toolbox::default();
    Shelf::default().open(Some(&folder), &mut profile).unwrap();
    let installed = find(&profile, "Exchange stamps").unwrap();
    let actual = brush_of(installed, false, false).unwrap();
    assert_eq!(actual.pictures, expected_brush.pictures);
    assert_eq!(actual.preset.tip, expected_brush.preset.tip);
    assert_eq!(
        brush_of(installed, true, false).unwrap().pictures,
        expected_eraser.pictures
    );
    let resources = actual.resources();
    assert_eq!(resources.pictures.len(), 3);
    assert_eq!(resources.dual_pictures.len(), 1);
    assert!(resources.paper.is_some());
    assert_eq!(
        Behaviours::from_preset(&actual.preset).dry_medium,
        Some(DryMedium::Charcoal)
    );
    assert_eq!(sample(installed), expected);
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn shared_brush_image_pipe_keeps_order_and_paint_after_transfer() {
    let name = EntityId::new().to_string();
    let tips = (0..5)
        .map(|i| {
            Arc::new(
                TipShape::from_imported_rgba(
                    &format!("{name} {i}"),
                    &[i * 57, 110, 230, 245 - i * 25].repeat(4),
                    2,
                    2,
                )
                .unwrap(),
            )
        })
        .collect::<Vec<_>>();
    let shapes =
        crate::brush::legacy::install_shapes_after(&tips, str::to_owned, || Ok(())).unwrap();
    let original = SubTool::new(
        Tool::Brush,
        &name,
        0,
        Tip {
            shape: shapes[0],
            shape_count: 5,
            size: 10.,
            keep_colors: true,
            ..Default::default()
        },
    );
    let bytes = export(std::slice::from_ref(&original)).unwrap();
    let package = inspect(&bytes).unwrap();
    let mut tools = Toolbox::default();
    Shelf::default().add(None, &mut tools, &package).unwrap();
    let received = find(&tools, &name).unwrap();
    assert_eq!(tips_of(received).len(), 5);
    assert_eq!(sample(&original), sample(received));
    assert!(export(std::slice::from_ref(received)).unwrap() == bytes);
    let mut revised = received.clone();
    revised.tip.size = 29.;
    assert!(export(&[revised]).unwrap() != bytes);
}

#[test]
fn shared_brush_conflicts_preserve_the_original_engine_and_mix() {
    let mut source = SubTool::builtin(Tool::Blend, "Blend").unwrap();
    source.tip.size = 37.;
    let mut rows = preset_rows_of(&source);
    rows.mixing_space = MixingSpace::Pigment;
    source.brush_rows.preset = Some(rows);
    let mut wet = SubTool::new(
        Tool::Brush,
        "Two loads",
        0,
        Tip {
            mix: 0.7,
            ..Default::default()
        },
    );
    let mut settings = preset_rows_of(&wet);
    let split = Some(SplitLoad {
        angle: 43.,
        softness: 0.7,
    });
    settings.split_load = split;
    wet.brush_rows.preset = Some(settings);
    let package = inspect(&export(&[source, wet]).unwrap()).unwrap();
    let mut tools = Toolbox::default();
    let original = find(&tools, "Blend").unwrap().clone();
    let mut shelf = Shelf::default();
    let report = shelf.add(None, &mut tools, &package).unwrap();
    assert_eq!(
        report,
        Installed {
            added: 2,
            renamed: 1,
            ..Default::default()
        }
    );
    assert_eq!(find(&tools, "Blend"), Some(&original));
    let imported = find(&tools, "Blend 2").unwrap();
    let preset = brush_of(imported, false, false).unwrap().preset;
    assert!(matches!(
        preset.engine,
        sue_model::brush::EngineKind::Blend(_)
    ));
    assert_eq!(MixingSpace::of_preset(&preset), MixingSpace::Pigment);
    assert_eq!(
        SplitLoad::of_preset(&brush_of(tools.current(), false, false).unwrap().preset),
        split
    );
    assert_eq!(shelf.add(None, &mut tools, &package).unwrap().skipped, 2);

    let mut paint = crate::studio::SuePaint {
        toolbox: tools,
        ..Default::default()
    };
    paint.brush_work.shared = shelf;
    pick_name(&mut paint.toolbox, "Blend 2");
    paint.toolbox.current_mut().tip.size = 93.;
    paint.reset_current_sub();
    let restored = paint.toolbox.current();
    assert_eq!(restored.name, "Blend 2");
    assert_eq!(restored.tip.size, 37.);
    assert_eq!(
        MixingSpace::of_preset(&brush_of(restored, false, false).unwrap().preset),
        MixingSpace::Pigment
    );
    assert_eq!(find(&paint.toolbox, "Blend"), Some(&original));
}

#[test]
fn shared_brush_rejects_unsupported_missing_damaged_or_unbounded_rows() {
    assert!(export(&[SubTool::new(Tool::Fill, "Fill", 0, Tip::default())]).is_err());
    let mut sub = SubTool::new(Tool::Pen, "Incomplete", 0, Tip::default());
    sub.tip.shape = u32::MAX;
    assert!(export(std::slice::from_ref(&sub)).is_err());
    sub.tip.shape = 0;
    sub.tip.shape_count = u32::MAX;
    assert!(export(std::slice::from_ref(&sub)).is_err());
    sub.tip.shape_count = 1;
    let valid = export(std::slice::from_ref(&sub)).unwrap();
    assert!(inspect(&valid[..valid.len() - 1]).is_err());
    let mut damaged = valid.clone();
    damaged[44] ^= 3;
    assert!(inspect(&damaged).is_err());
    let mut trailing = valid.clone();
    trailing.push(0);
    assert!(inspect(&trailing).is_err());
    let file = sue_core::SueFile::from_bytes(&valid).unwrap();
    let mut newer = sue_core::SueFile::new();
    let mut chunk = file.chunks()[0].clone();
    chunk.version += 1;
    newer.set(chunk);
    assert!(inspect(&newer.to_bytes()).is_err());
    sub.behaviours = Some(Behaviours {
        dual: Some(DualBrush {
            pictures: vec![[0xaa; 32]],
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(export(&[sub]).is_err());
}

#[test]
fn shared_brush_profile_keeps_renames_and_deletions_and_rejects_a_stale_writer() {
    let folder = std::env::temp_dir().join(format!("sue-brush-{}", EntityId::new()));
    let package =
        inspect(&export(&[SubTool::new(Tool::Brush, "Local ochre", 0, Tip::default())]).unwrap())
            .unwrap();
    let mut first = Shelf::default();
    let mut tools = Toolbox::default();
    first.add(Some(&folder), &mut tools, &package).unwrap();
    let mut other = Shelf::default();
    let mut stale = Toolbox::default();
    other.open(Some(&folder), &mut stale).unwrap();
    tools.current_mut().name = "Local red".into();
    first.follow(Some(&folder), &mut tools).unwrap();
    let another =
        inspect(&export(&[SubTool::new(Tool::Brush, "New blue", 0, Tip::default())]).unwrap())
            .unwrap();
    assert!(other.add(Some(&folder), &mut stale, &another).is_err());
    assert!(find(&stale, "New blue").is_none());
    let mut fresh = Toolbox::default();
    Shelf::default().open(Some(&folder), &mut fresh).unwrap();
    assert!(find(&fresh, "Local red").is_some());
    assert!(find(&fresh, "Local ochre").is_none());
    let index = tools.current_entry().picked();
    assert!(tools.delete_sub(Tool::Brush, index));
    first.follow(Some(&folder), &mut tools).unwrap();
    let mut fresh = Toolbox::default();
    Shelf::default().open(Some(&folder), &mut fresh).unwrap();
    assert!(find(&fresh, "Local red").is_none());
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

fn brush_row(name: &str, size: f32) -> SubTool {
    SubTool::new(
        Tool::Brush,
        name,
        0,
        Tip {
            size,
            ..Default::default()
        },
    )
}

#[test]
fn shared_brush_named_copies_travel_together_and_reimport_once() {
    let mut sender = Toolbox::default();
    let mut shelf = Shelf::default();
    let initial = inspect(&export(&[brush_row("Violet ink", 17.)]).unwrap()).unwrap();
    shelf.add(None, &mut sender, &initial).unwrap();
    let index = sender.current_entry().picked();
    sender.duplicate_sub(Tool::Brush, index);
    sender.current_mut().name = "Second violet".into();
    shelf.follow(None, &mut sender).unwrap();
    let rows = [
        find(&sender, "Violet ink").unwrap().clone(),
        sender.current().clone(),
    ];
    let group = inspect(&export(&rows).unwrap()).unwrap();
    let mut receiver = Toolbox::default();
    let mut shelf = Shelf::default();
    assert_eq!(shelf.add(None, &mut receiver, &group).unwrap().added, 2);
    assert_eq!(shelf.add(None, &mut receiver, &group).unwrap().skipped, 2);
    for name in ["Violet ink", "Second violet"] {
        assert!(find(&receiver, name).unwrap().shared_brush.is_some());
    }
    for reverse in [true, false] {
        let mut group = group.clone();
        if reverse {
            group.rows.reverse();
        }
        let mut tools = Toolbox::default();
        let mut shelf = Shelf::default();
        shelf.add(None, &mut tools, &initial).unwrap();
        let added = shelf.add(None, &mut tools, &group).unwrap();
        assert_eq!((added.added, added.skipped, added.renamed), (1, 1, 0));
        assert!(find(&tools, "Second violet").is_some());
        assert_eq!(shelf.add(None, &mut tools, &group).unwrap().skipped, 2);
    }
}

#[test]
fn shared_brush_erasing_multiple_layers_requires_an_explicit_pick() {
    let folder = std::env::temp_dir().join(format!("sue-brush-{}", EntityId::new()));
    let mut danger = SubTool::builtin(Tool::Eraser, "Multiple layers").unwrap();
    danger.tip.size = 77.;
    let ordinary = brush_row("Ink sibling", 16.);
    let package = inspect(&export(&[ordinary, danger]).unwrap()).unwrap();
    assert!(!package.rows[0].all_layers());
    assert!(package.rows[1].all_layers());
    let mut tools = Toolbox::default();
    tools.pick(Tool::Pen);
    let before = tools.current().clone();
    let eraser = tools.picked(Tool::Eraser);
    let mut shelf = Shelf::default();
    assert_eq!(
        shelf
            .add(Some(&folder), &mut tools, &package)
            .unwrap()
            .added,
        2
    );
    let mut next = Toolbox::default();
    next.pick(Tool::Pen);
    Shelf::default().open(Some(&folder), &mut next).unwrap();
    for palette in [&mut tools, &mut next] {
        assert_eq!(palette.current(), &before);
        assert_eq!(palette.picked(Tool::Eraser), eraser);
        pick_name(palette, "Multiple layers 2");
        assert_eq!(palette.current().tip.size, 77.);
        assert!(crate::canvas::engine::behaviours_of(palette.current()).all_layers);
    }
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn shared_brush_band_and_skyline_arrive_as_they_were() {
    for (name, tips, long) in [("Brick wall", 1, 2), ("Distant city", 5, 1)] {
        let tools = Toolbox::default();
        let mut original = find(&tools, name).unwrap().clone();
        original.name = format!("My {name}");
        let bytes = export(std::slice::from_ref(&original)).unwrap();
        let package = inspect(&bytes).unwrap();
        let mut fresh = Toolbox::default();
        Shelf::default().add(None, &mut fresh, &package).unwrap();
        let received = find(&fresh, &original.name).unwrap();
        let shapes = tips_of(received);
        assert_eq!(shapes.len(), tips, "{name}");
        assert_ne!(shapes, tips_of(&original), "{name}: the packed ones");
        for id in shapes {
            assert_eq!(crate::brush::shape(id).unwrap().long, long, "{name}");
        }
        assert_eq!(sample(&original), sample(received), "{name}");
    }
}

#[test]
fn shared_brush_maps_are_unique_per_role_but_keep_all_ordered_dabs() {
    let label = EntityId::new().to_string();
    let hash = crate::material_props::register_paper(&label, &[0, 0, 0, 87], 1, 1).unwrap();
    let mut source = brush_row("Repeated stamps", 15.);
    source.behaviours = Some(Behaviours {
        dual: Some(DualBrush {
            pictures: vec![hash; MAX_TIPS],
            ..Default::default()
        }),
        texture: Some(TextureChoice {
            paper: PaperChoice::Picture(hash),
            settings: TextureSettings::default(),
        }),
        ..Default::default()
    });
    let mut package = inspect(&export(&[source]).unwrap()).unwrap();
    let row = package.rows[0].clone();
    package.rows.resize(MAX_ROWS, row.clone());
    assert_eq!(package.maps().len(), 2);
    assert_eq!(package.art.len(), 1);
    package.register_maps();
    let sub = row.materialize(&BTreeMap::new()).unwrap();
    assert_eq!(
        sub.behaviours.unwrap().dual.unwrap().pictures,
        vec![hash; MAX_TIPS]
    );
    let before = crate::material_props::paper(&hash).unwrap();
    let replacement = crate::material_props::register_paper(&label, &[0, 0, 0, 34], 1, 1).unwrap();
    assert_ne!(replacement, hash);
    assert_eq!(crate::material_props::paper(&hash).unwrap(), before);
    assert!(crate::material_props::papers().contains(&(label, replacement)));
}

#[test]
fn shared_brush_deleting_donors_preserves_default_and_registered_shape_resources() {
    use crate::brush_rows::{Kept, default_key};
    let unique = EntityId::new().to_string();
    let folder = std::env::temp_dir().join(format!("sue-brush-{unique}"));
    let mut source = brush_row("Tip donor", 12.);
    source.tip.shape = stamp(&unique, [11, 85, 129, 231]);
    let hash = crate::material_props::register_paper(&unique, &[0, 0, 0, 187], 1, 1).unwrap();
    source.behaviours = Some(Behaviours {
        dual: Some(DualBrush {
            pictures: vec![hash],
            ..Default::default()
        }),
        texture: Some(TextureChoice {
            paper: PaperChoice::Picture(hash),
            settings: TextureSettings::default(),
        }),
        ..Default::default()
    });
    let mut second = brush_row("Shape donor", 11.);
    second.tip.shape = stamp(&format!("{unique} shape"), [221, 12, 91, 73]);
    let mut spare = brush_row("Unused donor", 10.);
    spare.tip.shape = stamp(&format!("{unique} spare"), [32, 74, 213, 89]);
    let group = inspect(&export(&[source, second, spare]).unwrap()).unwrap();
    assert_eq!(group.art.len(), 4);
    let mut shelf = Shelf::default();
    let mut tools = Toolbox::default();
    shelf.add(Some(&folder), &mut tools, &group).unwrap();
    let donor = find(&tools, "Tip donor").unwrap().clone();
    let shape = find(&tools, "Shape donor").unwrap().clone();
    tools.pick(Tool::Pen);
    let recipient = tools.current_mut();
    recipient.tip = donor.tip;
    recipient.behaviours.clone_from(&donor.behaviours);
    let mut kept = Kept::default();
    kept.defaults
        .insert(default_key(recipient), to_preset(recipient).unwrap());
    kept.shapes.push(to_preset(&shape).unwrap());
    kept.save(&folder).unwrap();
    shelf.pin_defaults(&kept);
    for label in ["Tip donor", "Shape donor", "Unused donor"] {
        pick_name(&mut tools, label);
        let at = tools.current_entry().picked();
        assert!(tools.delete_sub(Tool::Brush, at));
    }
    shelf.follow(Some(&folder), &mut tools).unwrap();
    // Check the file itself: in-process lookup could still find the
    // pictures through the global registry after a broken prune.
    let bytes = sue_platform::fs::read(folder.join("installed-brushes.suebrush")).unwrap();
    let local = file::decode_shelf(&bytes).unwrap();
    assert!(local.rows.is_empty());
    assert_eq!(local.art.len(), 3);
    assert!(local.art.contains_key(&hash));
    for sub in [&donor, &shape] {
        let tip = crate::brush::shape(sub.tip.shape).unwrap();
        assert!(local.art.contains_key(&art::shape_hash(&tip).unwrap()));
    }
    assert!(file::decode(&bytes).is_err());
    let mut fresh = Toolbox::default();
    let mut shelf = Shelf::default();
    shelf.open(Some(&folder), &mut fresh).unwrap();
    let kept = Kept::load(&folder).unwrap();
    shelf.pin_defaults(&kept);
    fresh.pick(Tool::Pen);
    assert!(kept.restore_default(fresh.current_mut()));
    assert_eq!(tips_of(fresh.current()), tips_of(&donor));
    assert_eq!(
        tips_of(&from_preset(Tool::Brush, &kept.shapes[0])),
        tips_of(&shape)
    );
    assert_eq!(
        fresh
            .current()
            .behaviours
            .as_ref()
            .unwrap()
            .dual
            .as_ref()
            .unwrap()
            .pictures,
        vec![hash]
    );
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

fn pick_name(tools: &mut Toolbox, name: &str) {
    let (slot, kind, index) = tools
        .slots()
        .iter()
        .enumerate()
        .find_map(|(at, slot)| {
            Some((
                at,
                slot.kind,
                slot.subs().iter().position(|sub| sub.name == name)?,
            ))
        })
        .unwrap();
    tools.pick_slot(slot);
    tools.pick_sub(kind, index);
}

#[test]
fn shared_brush_duplicate_reorder_rename_reset_and_restart_keep_independent_settings() {
    use crate::brush_rows::{Kept, default_key, default_name};
    use crate::studio::SuePaint;

    let folder = std::env::temp_dir().join(format!("sue-brush-{}", EntityId::new()));
    let package = inspect(&export(&[brush_row("Sienna", 12.)]).unwrap()).unwrap();
    let mut paint = SuePaint::default();
    paint
        .brush_work
        .shared
        .add(Some(&folder), &mut paint.toolbox, &package)
        .unwrap();
    let original = paint.toolbox.current().shared_brush.as_ref().unwrap().id;
    let slot = paint.toolbox.current_slot();
    let index = paint.toolbox.current_entry().picked();
    let group = paint.toolbox.current_entry().group_of(index);
    assert_eq!(
        paint
            .available_sub_tool_name(slot, index, " Sienna ", true)
            .as_deref(),
        Some("Sienna 2")
    );
    assert_eq!(
        paint.available_sub_tool_name(slot, index, "  ", false),
        None
    );
    paint.toolbox.current_mut().tip.size = 24.;
    paint.toolbox.duplicate_sub(Tool::Brush, index);
    let duplicate = paint.toolbox.current().shared_brush.as_ref().unwrap().id;
    assert_ne!(original, duplicate);
    let copy = paint.toolbox.current_entry().picked();
    assert!(paint.toolbox.move_sub(slot, copy, slot, group, 0));
    // Simulate a rename that bypasses the naming dialog. Moving the copy
    // above its source must not give it the source's label or settings.
    paint.toolbox.current_mut().name = "Sienna".into();
    paint
        .brush_work
        .shared
        .follow(Some(&folder), &mut paint.toolbox)
        .unwrap();
    assert_eq!(paint.toolbox.current().name, "Sienna 2");
    assert_eq!(
        find(&paint.toolbox, "Sienna")
            .unwrap()
            .shared_brush
            .as_ref()
            .unwrap()
            .id,
        original
    );
    paint.toolbox.current_mut().tip.size = 44.;
    paint.reset_current_sub();
    assert_eq!(paint.toolbox.current().tip.size, 24.);
    let old = to_preset(&brush_row("Sienna 2", 88.)).unwrap();
    paint
        .brush_work
        .kept
        .defaults
        .insert(default_name(Tool::Brush, "Sienna 2"), old);
    paint.reset_current_sub();
    assert_eq!(paint.toolbox.current().tip.size, 24.);
    // Save a default, rename, and ensure Reset uses that local ID.
    paint.toolbox.current_mut().tip.size = 51.;
    let row = paint.toolbox.current();
    paint
        .brush_work
        .kept
        .defaults
        .insert(default_key(row), to_preset(row).unwrap());
    paint.toolbox.current_mut().name = "Rust wash".into();
    paint
        .brush_work
        .shared
        .follow(Some(&folder), &mut paint.toolbox)
        .unwrap();
    paint.toolbox.current_mut().tip.size = 71.;
    paint.toolbox.current_mut().locked = true;
    paint.reset_current_sub();
    assert_eq!(paint.toolbox.current().tip.size, 71.);
    paint.toolbox.current_mut().locked = false;
    paint.reset_current_sub();
    assert_eq!(paint.toolbox.current().name, "Rust wash");
    assert_eq!(paint.toolbox.current().tip.size, 51.);
    let exported =
        inspect(&export(std::slice::from_ref(paint.toolbox.current())).unwrap()).unwrap();
    assert!(exported.rows[0].id.is_nil());
    let defaults = paint.brush_work.kept.to_file();
    drop(paint);

    let mut fresh = SuePaint::default();
    fresh
        .brush_work
        .shared
        .open(Some(&folder), &mut fresh.toolbox)
        .unwrap();
    fresh.brush_work.kept = Kept::from_file(&defaults).unwrap();
    pick_name(&mut fresh.toolbox, "Rust wash");
    assert_eq!(
        fresh.toolbox.current().shared_brush.as_ref().unwrap().id,
        duplicate
    );
    assert_eq!(fresh.toolbox.current().tip.size, 24.);
    assert!(
        fresh
            .brush_work
            .kept
            .restore_default(fresh.toolbox.current_mut())
    );
    assert_eq!(fresh.toolbox.current().name, "Rust wash");
    assert_eq!(fresh.toolbox.current().tip.size, 51.);
    pick_name(&mut fresh.toolbox, "Sienna");
    assert_eq!(
        fresh.toolbox.current().shared_brush.as_ref().unwrap().id,
        original
    );
    fresh.toolbox.current_mut().tip.size = 25.;
    fresh.reset_current_sub();
    assert_eq!(fresh.toolbox.current().tip.size, 12.);
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn shared_brush_legacy_duplicate_names_and_deleted_builtins_recover_on_restart() {
    use crate::studio::SuePaint;
    let folder = std::env::temp_dir().join(format!("sue-brush-{}", EntityId::new()));
    let mut paint = SuePaint::default();
    paint.toolbox.pick(Tool::Brush);
    let stock = paint.toolbox.current().name.clone();
    let index = paint.toolbox.current_entry().picked();
    assert_eq!(paint.toolbox.current().tool, Tool::Brush);
    assert!(paint.toolbox.delete_sub(Tool::Brush, index));
    let rows = [
        brush_row(&stock, 13.),
        brush_row(&stock, 17.),
        brush_row("Local wash", 26.),
        brush_row("Local wash", 27.),
        brush_row("Local wash 2", 28.),
    ];
    // Unidentified legacy shelf contains duplicate labels, including a
    // stock label temporarily absent from the user's toolbox.
    let legacy = export(&rows).unwrap();
    sue_platform::fs::create_dir_all(&folder).unwrap();
    sue_platform::fs::write_new(&folder.join("installed-brushes.suebrush"), &legacy).unwrap();
    paint
        .brush_work
        .shared
        .open(Some(&folder), &mut paint.toolbox)
        .unwrap();
    let snapshot = |tools: &Toolbox| {
        tools
            .slots()
            .iter()
            .flat_map(|slot| slot.subs())
            .filter_map(|sub| {
                Some((
                    sub.name.clone(),
                    (sub.shared_brush.as_ref()?.id, sub.tip.size),
                ))
            })
            .collect::<BTreeMap<_, _>>()
    };
    let names = snapshot(&paint.toolbox);
    assert_eq!(names.len(), rows.len());
    assert!(!names.contains_key(&stock));
    assert_eq!(names["Local wash"].1, 26.);
    assert_eq!(names["Local wash 2"].1, 28.);
    assert_eq!(names["Local wash 3"].1, 27.);
    pick_name(&mut paint.toolbox, "Local wash");
    let slot = paint.toolbox.current_slot();
    let index = paint.toolbox.current_entry().picked();
    let allowed = paint
        .available_sub_tool_name(slot, index, &stock, false)
        .unwrap();
    assert_ne!(allowed, stock);
    assert!(!names.contains_key(&allowed));
    let mut fresh = Toolbox::default();
    Shelf::default().open(Some(&folder), &mut fresh).unwrap();
    assert_eq!(snapshot(&fresh), names);
    assert!(find(&fresh, &stock).unwrap().shared_brush.is_none());
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn shared_brush_preflight_rejects_stale_full_or_conflicting_profiles_before_picker_changes() {
    let unique = EntityId::new();
    let folder = std::env::temp_dir().join(format!("sue-brush-{unique}"));
    let mut source = brush_row("Marked ink", 9.);
    source.tip.shape = stamp(&unique.to_string(), [231, 70, 20, 231]);
    let mut package = inspect(&export(&[source]).unwrap()).unwrap();
    let label = package
        .art
        .values()
        .find_map(|art| match art {
            Art::Tip(shape) => Some(shape.name.clone()),
            _ => None,
        })
        .unwrap();
    // A real texture absent from both registries on the receiving side.
    let picture = crate::vector::BrushPicture {
        width: 4,
        height: 4,
        coverage: Arc::from(unique.to_bytes()),
        rgb: None,
    };
    let hash = picture.hash();
    package.art.insert(hash, Art::Map(picture));
    let preset = Arc::make_mut(&mut package.rows[0].preset);
    Behaviours {
        texture: Some(TextureChoice {
            paper: PaperChoice::Picture(hash),
            settings: TextureSettings::default(),
        }),
        ..Default::default()
    }
    .write_to(preset);
    put(preset, STYLE, vec![0, 0, 1]);
    let package = inspect(&file::encode(&package).unwrap()).unwrap();
    let absent = || {
        assert!(crate::material_props::paper(&hash).is_none());
        assert!(
            !crate::brush::shapes()
                .iter()
                .any(|(_, name)| name == &label)
        );
    };
    absent();

    let initial = inspect(&export(&[brush_row("Test hue", 13.)]).unwrap()).unwrap();
    let mut current = Shelf::default();
    let mut tools = Toolbox::default();
    current.add(Some(&folder), &mut tools, &initial).unwrap();
    let mut stale = Shelf::default();
    let mut old = Toolbox::default();
    stale.open(Some(&folder), &mut old).unwrap();
    tools.current_mut().name = "Updated hue".into();
    current.follow(Some(&folder), &mut tools).unwrap();
    let path = folder.join("installed-brushes.suebrush");
    let saved = sue_platform::fs::read(&path).unwrap();
    assert!(stale.add(Some(&folder), &mut old, &package).is_err());
    assert!(find(&old, "Marked ink").is_none());
    absent();
    let mut full = package.clone();
    for index in 1..MAX_ROWS {
        let mut row = package.rows[0].clone();
        row.name = format!("Marked ink {index}");
        Arc::make_mut(&mut row.preset).name.clone_from(&row.name);
        full.rows.push(row);
    }
    assert!(current.add(Some(&folder), &mut tools, &full).is_err());
    assert!(find(&tools, "Marked ink").is_none());
    absent();

    // A custom tip whose label happens to match an incoming tagged tip.
    let other = stamp(&label, [0, 0, 0, 255]);
    let before = crate::brush::shape(other).unwrap();
    assert!(current.add(Some(&folder), &mut tools, &package).is_err());
    assert_eq!(crate::brush::shape(other).unwrap(), before);
    assert!(crate::material_props::paper(&hash).is_none());
    assert_eq!(sue_platform::fs::read(&path).unwrap(), saved);
    sue_platform::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn shared_wet_brush_keeps_the_senders_paper_even_after_factory_changes() {
    use sue_brush::paint::field as paint;
    for name in [
        "Round watercolor brush",
        "Flat watercolor brush",
        "Oil paint",
        "Thick oil paint",
    ] {
        let mut factory = SubTool::builtin(Tool::Brush, name).unwrap();
        factory.tip.size = 13.;
        let bytes = export(std::slice::from_ref(&factory)).unwrap();
        let mut package = inspect(&bytes).unwrap();
        // Contact pictures travel in the package alongside the paper.
        let tips = package.register_tips(|| Ok(())).unwrap();
        assert_eq!(tips.len(), 1, "{name}");
        let current = package.rows[0].materialize(&tips).unwrap();
        assert!(
            sample(&current).bytes() == sample(&factory).bytes(),
            "{name}"
        );
        // Recreate an exchange row from before the responsive fields existed.
        let p = Arc::make_mut(&mut package.rows[0].preset);
        p.extra.retain(|(key, _)| {
            !matches!(
                key.as_str(),
                paint::TEXTURE_FOLLOW_SIZE
                    | paint::TEXTURE_VARY
                    | paint::WATERCOLOR_FOLLOW_SIZE
                    | paint::WET_DEPOSIT
            )
        });
        assert_eq!(p.extra(STYLE).unwrap()[2], 0);
        let old = file::encode(&package).unwrap();
        let restored = inspect(&old).unwrap();
        let pictures = restored.register_tips(|| Ok(())).unwrap();
        let prior = restored.rows[0].materialize(&pictures).unwrap();
        let settings = Behaviours::from_preset(&brush_of(&prior, false, false).unwrap().preset);
        let texture = settings.texture.as_ref().unwrap();
        assert!(!texture.settings.vary_stroke && !texture.settings.follow_size);
        assert!(!settings.edge_follows_size);
        assert!(!texture.settings.wet_deposit);
        assert!(sample(&current).bytes() != sample(&prior).bytes(), "{name}");
        assert_eq!(export(&[prior]).unwrap(), old);
    }
}
