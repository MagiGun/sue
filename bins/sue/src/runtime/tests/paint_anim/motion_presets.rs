//! Exercise the actual motion library dialog and its file-pick callbacks.

use super::*;
use sue_paint::anim::motion::{self, presets};
use sue_platform::fs;

fn save_motion(paint: &mut PaintDriver) -> sue_core::EntityId {
    paint.new_timeline();
    paint.command("anim.key.layer");
    for _ in 0..6 {
        paint.command("anim.next");
    }
    paint.command("anim.key.layer");
    paint.command("anim.first");
    paint.settle(3);
    let layer = paint
        .runtime
        .engine
        .world
        .arena
        .iter()
        .find_map(|(_, entity)| motion::keyframes_on(entity).then_some(entity.id()))
        .unwrap();
    let before = arena_bytes(paint);
    let depth = paint.runtime.engine.history.depth();
    paint.command("anim.motion");
    paint.settle(4);
    assert!(paint.rect_of("Motion Presets").is_some());
    assert!(paint.rect_of("Save Motion").is_some());
    fill(paint, "Preset name", "Arm swing");
    paint.click_text("OK");
    paint.settle(3);
    assert!(arena_bytes(paint) == before);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    assert!(
        library(paint)
            .get(presets::Motion::target(false), "Arm swing")
            .is_some()
    );
    layer
}

fn library(paint: &PaintDriver) -> sue_core::PresetLibrary {
    let path = paint.root.join("data/paint/motion_presets.suemotions");
    presets::read_library(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn sue_paint_motion_presets_reopen_preview_cancel_apply_and_undo_as_one_edit() {
    let mut paint = PaintDriver::new("paint-motion-presets");
    let layer = save_motion(&mut paint);
    let initial = arena_bytes(&paint);
    let depth = paint.runtime.engine.history.depth();
    for _ in 0..9 {
        paint.command("anim.next");
    }
    paint.command("anim.motion");
    paint.settle(4);
    for text in [
        "Apply Motion",
        "Arm swing",
        "Keep duration",
        "Start from current pose",
    ] {
        assert!(paint.rect_of(text).is_some(), "{text}: {:?}", paint.texts);
    }
    press(&mut paint, egui::Key::Escape);
    assert!(arena_bytes(&paint) == initial);
    paint.command("anim.motion");
    paint.settle(4);
    paint.click_text("OK");
    paint.settle(3);
    let frames: Vec<_> = motion::key_times(&paint.runtime.engine.world.arena, layer)
        .iter()
        .map(|time| time.frame(timeline_of(&paint).rate))
        .collect();
    assert_eq!(frames, [0, 6, 8, 9, 15]);
    assert_eq!(paint.runtime.engine.history.depth(), depth + 1);
    let after = arena_bytes(&paint);
    paint.command("edit.undo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == initial);
    paint.command("edit.redo");
    paint.settle(2);
    assert!(arena_bytes(&paint) == after);
}

#[test]
fn sue_paint_motion_presets_portable_export_duplicate_import_and_library_undo() {
    let mut paint = PaintDriver::new("paint-motion-share");
    save_motion(&mut paint);
    let initial = library(&paint);
    let depth = paint.runtime.engine.history.depth();
    let path = paint.root.join("swing.suemotion");
    paint.command("anim.motion");
    paint.settle(4);
    paint.click_text("Apply Motion");
    paint.click_text("Export Motion");
    paint.click_text("OK");
    picked(&mut paint, "anim-motion-write", &path);
    let preset = presets::decode(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(preset.name, "Arm swing");
    picked(&mut paint, "anim-motion-read", &path);
    let duplicate = library(&paint);
    assert_eq!(duplicate.iter().count(), 2);
    assert!(duplicate.get(&preset.target, "Arm swing 2").is_some());
    paint.command("anim.motion");
    paint.settle(4);
    paint.click_text("Apply Motion");
    paint.click_text("Undo Library Change");
    paint.click_text("OK");
    paint.settle(4);
    assert_eq!(library(&paint), initial);
    assert_eq!(paint.runtime.engine.history.depth(), depth);
    fs::write(&path, b"invalid motion").unwrap();
    picked(&mut paint, "anim-motion-read", &path);
    assert_eq!(library(&paint), initial);
}

#[test]
fn graph_on_an_individual_cel_never_offers_the_previous_tracks_motion() {
    let mut paint = PaintDriver::new("paint-graph-cel-target");
    paint.new_timeline();
    paint.command("anim.layer.folder");
    paint.command("anim.cel.new");
    paint.settle(3);
    paint.command("anim.key.layer");
    paint.command("anim.graph");
    paint.settle(4);
    let before = arena_bytes(&paint);
    paint.command("anim.motion");
    paint.settle(4);
    assert!(paint.rect_of("Preset name").is_none());
    assert!(arena_bytes(&paint) == before);
}
