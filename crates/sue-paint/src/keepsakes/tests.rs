use sue_core::{Arena, JobPool, UndoStack};

use super::*;
use crate::extras::Workspace;
use crate::panels::auto_action::AutoActions;
use crate::three::world;
use crate::tools::{Tool, Toolbox};

/// The files `keepsake` becomes, and what it had to leave out.
fn made(keepsake: Keepsake) -> Made {
    match keepsake.source {
        KeepsakeSource::Make(make) => JobPool::inline()
            .spawn("make", move |job| Ok(make(job)))
            .wait()
            .unwrap(),
        KeepsakeSource::Bytes(bytes) => Made {
            files: vec![bytes],
            left: Vec::new(),
        },
        _ => panic!("{} is made here", keepsake.name),
    }
}

/// The names of the pictures `file` gives as open copies, with their
/// bytes.
fn copies(file: SueFile, title: &str) -> Vec<(String, Vec<u8>)> {
    let title = title.to_owned();
    JobPool::inline()
        .spawn("copies", move |job| {
            let mut found = Vec::new();
            open_copies(&file, &title, job, &mut |name, bytes| {
                found.push((name.to_owned(), bytes.to_vec()));
                Ok(())
            })?;
            Ok(found)
        })
        .wait()
        .unwrap()
}

#[test]
fn only_what_a_person_made_is_kept_and_its_own_import_reads_it() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = SuePaint::default();
    let mut kept = Vec::new();
    paint.keep_brushes(&mut kept);
    paint.keep_colors(&mut kept);
    paint.keep_actions(&mut kept);
    paint.keep_workspaces(&mut kept);
    assert!(kept.is_empty(), "Sue Paint's own are not theirs: {kept:?}");

    paint.toolbox.duplicate_sub(Tool::Pen, 0);
    let copy = paint
        .toolbox
        .subs(Tool::Pen)
        .iter()
        .find(|sub| is_own(sub))
        .expect("the copy has a name of its own")
        .name
        .clone();
    // Any other name than the ones it brings.
    paint.color_sets.new_set("Sky/sea");
    paint.auto.set_name = "Clean up".to_owned();
    paint.auto.sets = AutoActions::builtin();
    paint.auto.sets.remove(0);
    let lines = paint.workspace_now("Inking").lines;
    paint.workspaces.push(Workspace {
        name: "Inking [night]".to_owned(),
        lines,
    });

    paint.keep_brushes(&mut kept);
    paint.keep_colors(&mut kept);
    paint.keep_actions(&mut kept);
    paint.keep_workspaces(&mut kept);
    let names: Vec<&str> = kept.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "My brushes.suebrush",
            "Sky_sea.gpl",
            "Clean up.sueactions",
            "Inking _night_.sueworkspace",
        ]
    );
    assert!(
        kept.iter()
            .all(|one| one.count == 1 && !one.back.is_empty())
    );
    let mut bytes = kept.into_iter().map(|one| {
        let mut made = made(one);
        assert_eq!((made.files.len(), made.left.len()), (1, 0));
        made.files.remove(0)
    });
    // Each comes back through its own import.
    let brushes = bytes.next().unwrap();
    assert!(share::inspect(&brushes).is_ok(), "{copy} comes back");
    let colors = String::from_utf8(bytes.next().unwrap()).unwrap();
    assert!(colors.starts_with("GIMP Palette"), "{colors}");
    let actions = String::from_utf8(bytes.next().unwrap()).unwrap();
    let mut other = SuePaint::default();
    other.auto.load(Some(&actions));
    assert_eq!(other.auto.set_name, "Clean up");
    let space = String::from_utf8(bytes.next().unwrap()).unwrap();
    assert!(other.preview_workspace(&space).is_ok());
}

#[test]
fn brushes_too_many_for_one_file_go_into_several() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut paint = SuePaint::default();
    for _ in 0..BRUSHES + 4 {
        paint.toolbox.duplicate_sub(Tool::Pen, 0);
    }
    let mut kept = Vec::new();
    paint.keep_brushes(&mut kept);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].count, BRUSHES + 4);
    let made = made(kept.remove(0));
    assert_eq!((made.files.len(), made.left.len()), (2, 0));
}

#[test]
fn a_file_that_refuses_one_thing_still_takes_the_others() {
    let mut made = Made::default();
    pack_up(
        &[1, 2, 3, 4, 5],
        &|some: &[i32]| {
            if some.contains(&4) {
                Err("too large".to_owned())
            } else {
                Ok(some.iter().map(|one| *one as u8).collect())
            }
        },
        &|one| format!("Brush {one}"),
        &mut made,
    );
    assert_eq!(made.files.concat(), [1, 2, 3, 5]);
    assert_eq!(made.left, ["Brush 4: too large"]);
}

#[test]
fn the_brushes_that_came_with_sue_are_not_a_persons_own() {
    let toolbox = Toolbox::default();
    let own: Vec<&str> = toolbox
        .slots()
        .iter()
        .flat_map(|slot| slot.subs())
        .filter(|sub| is_own(sub))
        .map(|sub| sub.name.as_str())
        .collect();
    assert!(own.is_empty(), "{own:?}");
}

#[test]
fn a_story_becomes_a_clip_for_each_page_in_order() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let spec = sue_picture::doc::NewPicture {
        width: 40,
        height: 30,
        ..Default::default()
    };
    let mut arena = Arena::new();
    let (make, _, _) = story::create(&spec, 3, "Lighthouse", true).unwrap();
    UndoStack::new().apply(&mut arena, make).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let found = copies(file, "Lighthouse");
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Lighthouse 01.clip",
            "Lighthouse 02.clip",
            "Lighthouse 03.clip"
        ]
    );
    for (name, bytes) in &found {
        let read = sue_io::clip::read(bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!((read.width, read.height), (40, 30), "{name}");
    }
}

#[test]
fn a_page_with_a_world_camera_is_a_clip_too() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut arena = Arena::new();
    let (make, picture) = sue_picture::doc::create(&sue_picture::doc::NewPicture {
        width: 40,
        height: 30,
        ..Default::default()
    })
    .unwrap();
    let mut history = UndoStack::new();
    history.apply(&mut arena, make).unwrap();
    let (camera, _) = world::create(&arena, picture, None).unwrap();
    history.apply(&mut arena, camera).unwrap();
    let mut file = SueFile::new();
    file.set_arena(&arena);
    let found = copies(file, "Shot");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "Shot.clip");
    let mut back = Arena::new();
    let (mut edit, _, _) = crate::clip_io::open(&found[0].1, "Shot", "Open").unwrap();
    sue_core::ReversibleTransaction::apply(&mut edit, &mut back).unwrap();
    assert!(
        back.iter()
            .any(|(_, layer)| layer.name().ends_with("(camera)"))
    );
}
