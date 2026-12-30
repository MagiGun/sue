//! Saving and keeping work (P3-9): a save runs on a job while people go
//! on working, a failed save leaves the old file whole, every save writes
//! a preview, and unsaved work goes onto a journal.

use super::*;
use sue_core::file::THUMBNAIL;
use sue_core::{ComponentData, ComponentKind};

/// A runtime with a Square Post picture open in Sue Paint.
pub(super) fn with_picture(tag: &str, remembering: bool) -> (Runtime, PathBuf) {
    let (runtime, root) = runtime(tag);
    let mut runtime = runtime.remembering(remembering);
    runtime.request(
        ShellRequest::Create {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        Instant::now(),
    );
    std::fs::create_dir_all(&root).unwrap();
    (runtime, root)
}

/// The first layer with pixels, by handle.
fn first_raster(runtime: &Runtime) -> sue_core::AssetHandle {
    first_raster_in(&runtime.engine.world.arena)
}

/// The first layer with pixels in `arena`, by handle.
fn first_raster_in(arena: &sue_core::Arena) -> sue_core::AssetHandle {
    arena
        .iter()
        .find(|(_, entity)| {
            entity.class() == "sue.layer" && entity.component(ComponentKind::RasterTile2D).is_some()
        })
        .map(|(handle, _)| handle)
        .expect("a raster layer")
}

/// Paints a small square into the first layer, in place, the way a patch
/// does.
pub(super) fn paint(runtime: &mut Runtime, at: u32, shade: u8) {
    let handle = first_raster(runtime);
    let entity = runtime.engine.world.arena.get_mut(handle).unwrap();
    let Some(ComponentData::RasterTile2D(raster)) =
        entity.component_mut(ComponentKind::RasterTile2D)
    else {
        panic!("no pixels");
    };
    let stride = raster.width() as usize * 4;
    let bytes = raster.bytes_mut_in([at, at, 8, 8]).unwrap();
    for row in at..at + 8 {
        for column in at..at + 8 {
            let index = row as usize * stride + column as usize * 4;
            bytes[index..index + 4].copy_from_slice(&[shade, 0, 0, 255]);
        }
    }
}

/// A writer that fails after `left` bytes.
struct Cut<'a> {
    out: &'a mut Vec<u8>,
    left: u64,
}

impl std::io::Write for Cut<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.left == 0 {
            return Err(std::io::Error::other("cut"));
        }
        let take = bytes.len().min(self.left as usize);
        self.out.extend_from_slice(&bytes[..take]);
        self.left -= take as u64;
        Ok(take)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What a save of `arena` into a new file writes.
fn saved_alone(arena: &sue_core::Arena) -> Vec<u8> {
    let mut file = SueFile::new();
    crate::runtime::save::fill(
        &mut file,
        arena,
        &sue_core::pixels::PixelOptions::SAVE,
        None,
    );
    file.to_bytes()
}

#[test]
fn painting_goes_on_while_a_save_runs_and_the_file_equals_a_save_in_place() {
    let (mut runtime, root) = with_picture("save-job", false);
    paint(&mut runtime, 10, 200);
    let before = runtime.engine.world.arena.clone();
    let path = root.join("busy.sue");
    let (go, gate) = std::sync::mpsc::channel();
    runtime.save_gate = Some(gate);
    runtime.start_save(&path);
    // The job waits at the gate: the save is running, and painting goes
    // on in the meantime, untouched by it and not touching it.
    assert!(runtime.is_saving());
    let copies = sue_core::shared_copies();
    paint(&mut runtime, 40, 90);
    assert_eq!(
        sue_core::shared_copies() - copies,
        1,
        "the stroke copies the snapshot's layer once"
    );
    // A second save asked for meanwhile follows the first.
    let later = root.join("later.sue");
    runtime.start_save(&later);
    go.send(()).unwrap();
    runtime.wait_jobs();
    assert!(!runtime.is_saving());
    // The file holds the document as it was when Save was chosen, byte
    // for byte what a save on this thread writes.
    let written = std::fs::read(&path).unwrap();
    assert_eq!(written, saved_alone(&before));
    // The later save holds the stroke made meanwhile.
    let after = std::fs::read(&later).unwrap();
    assert_eq!(after, saved_alone(&runtime.engine.world.arena));
    assert_ne!(after, written);
    assert_eq!(runtime.project(), Some(later.as_path()));
    // Each save is in the transfers list, done.
    let names: Vec<(String, bool)> = runtime
        .transfers
        .list()
        .iter()
        .filter(|transfer| transfer.label.ends_with(".sue"))
        .map(|transfer| {
            (
                transfer.label.clone(),
                transfer.state == sue_wm::TransferState::Done,
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("later.sue".to_owned(), true),
            ("busy.sue".to_owned(), true)
        ]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_save_that_fails_at_any_byte_leaves_the_old_file_whole() {
    let (mut runtime, root) = with_picture("save-fails", false);
    let path = root.join("safe.sue");
    runtime.save_project_to(&path).unwrap();
    let old = std::fs::read(&path).unwrap();
    paint(&mut runtime, 20, 70);
    let mut file = SueFile::new();
    crate::runtime::save::fill(
        &mut file,
        &runtime.engine.world.arena,
        &sue_core::pixels::PixelOptions::SAVE,
        None,
    );
    let new = file.to_bytes();
    assert_ne!(new, old);
    // A write that stops at any byte offset of the new file reports it
    // (in memory, every offset), so the rename never comes...
    for offset in 0..new.len() as u64 {
        let mut sink = Vec::new();
        let mut cut = Cut {
            out: &mut sink,
            left: offset,
        };
        assert!(
            file.write_to(&mut cut).is_err(),
            "a write cut at byte {offset} passed for whole"
        );
    }
    // ...and on disk, at offsets all through the file (the first and last
    // bytes, every chunk's start, and a stride between), the old file is
    // still all there, with nothing left beside it.
    let len = new.len() as u64;
    let mut offsets: Vec<u64> = (0..16).chain(len - 16..len).collect();
    offsets.extend((0..len).step_by(997));
    // The header is what an empty file holds before its end chunk.
    let mut at = SueFile::new().to_bytes().len() - 20;
    while at + 16 <= new.len() {
        offsets.extend([at as u64, at as u64 + 15]);
        let length = u64::from_le_bytes(new[at + 8..at + 16].try_into().unwrap()) as usize;
        at += 16 + length + 4;
    }
    for offset in offsets {
        assert!(crate::runtime::save::write_sue(&path, &file, None, Some(offset), None).is_err());
        assert!(
            std::fs::read(&path).unwrap() == old,
            "a write that failed at byte {offset} changed the old file"
        );
    }
    // Beside the project only the test home's data folder (where the
    // runtime harness keeps Sue Paint's layout).
    let beside: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "data")
        .collect();
    assert_eq!(beside, ["safe.sue"]);
    // Through the runtime: the failure is said, the project stays as it
    // was, and the next save (that works) writes the new file.
    runtime.fail_save_after = Some(100);
    runtime.start_save(&path);
    runtime.wait_jobs();
    assert_eq!(std::fs::read(&path).unwrap(), old);
    assert!(runtime.saved_at != Some(runtime.engine.world.arena.revision()));
    runtime.fail_save_after = None;
    runtime.save_project_to(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), new);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn every_save_writes_a_preview_and_a_file_without_one_gets_one() {
    let (mut runtime, root) = with_picture("preview", false);
    // A project saved without a preview, as older builds and other
    // programs may write it.
    let bare = root.join("bare.sue");
    let mut file = SueFile::new();
    file.set_arena(&runtime.engine.world.arena);
    assert!(file.chunk(THUMBNAIL).is_none());
    std::fs::write(&bare, file.to_bytes()).unwrap();
    runtime
        .open_project(&bare, &std::fs::read(&bare).unwrap())
        .unwrap();
    runtime.save_project_to(&bare).unwrap();
    let bytes = std::fs::read(&bare).unwrap();
    let thumb = sue_wm::files::thumbs::preview(&bytes, sue_wm::files::thumbs::SIDE)
        .expect("the saved project has a preview");
    // Square Post is square: a square card, of the paper's white.
    assert_eq!(thumb.size[0], thumb.size[1]);
    assert!(thumb.size[0] <= sue_wm::files::thumbs::SIDE);
    assert_eq!(&thumb.pixels[..4], &[255, 255, 255, 255]);
    // The preview follows the picture: a dark disc in the middle.
    let handle = first_raster(&runtime);
    let entity = runtime.engine.world.arena.get_mut(handle).unwrap();
    if let Some(ComponentData::RasterTile2D(raster)) =
        entity.component_mut(ComponentKind::RasterTile2D)
    {
        let (width, height) = (raster.width() as i64, raster.height() as i64);
        let radius = width.min(height) / 3;
        let bytes = raster.bytes_mut().unwrap();
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = (x - width / 2, y - height / 2);
                if dx * dx + dy * dy < radius * radius {
                    let at = ((y * width + x) * 4) as usize;
                    bytes[at..at + 4].copy_from_slice(&[30, 60, 160, 255]);
                }
            }
        }
    }
    runtime.save_project_to(&bare).unwrap();
    let again = std::fs::read(&bare).unwrap();
    shoot("project-card.png", &again);
    let painted = sue_wm::files::thumbs::preview(&again, 1024).unwrap();
    assert_ne!(painted.pixels, thumb.pixels);
    // Saving again with nothing changed writes the same bytes, and
    // re-encodes nothing.
    runtime.save_project_to(&bare).unwrap();
    assert_eq!(std::fs::read(&bare).unwrap(), again);
    assert_eq!(runtime.project_file.last_save().encoded, 0);
    let _ = std::fs::remove_dir_all(&root);
}

/// Writes the preview of the files browser for `bytes` as a PNG under the
/// plan's shots, to look at.
fn shoot(name: &str, bytes: &[u8]) {
    let Some(thumb) = sue_wm::files::thumbs::preview(bytes, sue_wm::files::thumbs::SIDE) else {
        return;
    };
    let dir = PathBuf::from(r"N:\Sue\plan\v0.0.8\shots\p3-9");
    if !dir.parent().is_some_and(Path::exists) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(png) = sue_io::encode_png_rgba(thumb.size[0], thumb.size[1], &thumb.pixels) {
        let _ = std::fs::write(dir.join(name), png);
    }
}

#[test]
fn suspension_keeps_the_latest_edit_without_waiting_for_a_save() {
    let (mut runtime, root) = with_picture("suspend-saving", true);
    paint(&mut runtime, 10, 50);
    let saving = runtime.engine.world.arena.revision();
    let (finish, gate) = std::sync::mpsc::channel();
    runtime.save_gate = Some(gate);
    runtime.start_save(&root.join("earlier.sue"));
    paint(&mut runtime, 20, 100);
    let latest = runtime.engine.world.arena.revision();
    runtime.suspend();
    assert!(runtime.keeping.is_some());
    assert!(runtime.is_saving());
    assert_eq!(runtime.saved_at, None);
    finish.send(()).unwrap();
    runtime.wait_jobs();
    assert_eq!(runtime.saved_at, Some(saving));
    assert_eq!(runtime.kept_at, Some(latest));
    let id = runtime.work.own_id(0);
    assert!(runtime.work.autosave(&id).unwrap().load().is_ok());
    runtime.suspend();
    assert!(runtime.keeping.is_none(), "same revision was already kept");
    runtime.save_project_to(&root.join("current.sue")).unwrap();
    assert!(runtime.work.autosave(&id).is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn suspension_retries_a_busy_keep_and_respects_disabled_recovery() {
    let (mut runtime, root) = with_picture("suspend-keep", true);
    paint(&mut runtime, 10, 50);
    let (finish, gate) = std::sync::mpsc::channel();
    runtime.keep_gate = Some(gate);
    runtime.autosave();
    paint(&mut runtime, 20, 100);
    let latest = runtime.engine.world.arena.revision();
    runtime.suspend();
    assert!(runtime.keep_pending);
    finish.send(()).unwrap();
    runtime.wait_jobs();
    assert!(!runtime.keep_pending);
    assert_eq!(runtime.kept_at, Some(latest));
    assert_eq!(runtime.saved_at, None);
    drop(runtime);
    let _ = std::fs::remove_dir_all(root);
    let (mut private, root) = with_picture("suspend-private", false);
    paint(&mut private, 10, 50);
    private.suspend();
    assert!(private.keeping.is_none());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn unsaved_work_is_kept_as_a_journal_and_recovers_from_a_cut() {
    let (mut runtime, root) = with_picture("journal", true);
    let start = Instant::now();
    // The first keep writes the work whole, with its preview.
    paint(&mut runtime, 0, 30);
    runtime.autosave();
    runtime.wait_jobs();
    let own = runtime.work.own_id(0);
    let kept = runtime.work.autosave(&own).cloned().unwrap();
    assert!(kept.file.exists() && !kept.journal().exists());
    shoot("kept-work-card.png", &std::fs::read(&kept.file).unwrap());
    let whole = std::fs::read(&kept.file).unwrap();
    // The next ones add records of what changed.
    paint(&mut runtime, 100, 60);
    runtime.autosave();
    runtime.wait_jobs();
    let after_two = runtime.engine.world.arena.clone();
    paint(&mut runtime, 200, 90);
    runtime.autosave();
    runtime.wait_jobs();
    assert_eq!(
        std::fs::read(&kept.file).unwrap(),
        whole,
        "the whole file stays"
    );
    let journal = std::fs::read(kept.journal()).unwrap();
    assert!(
        journal.len() < whole.len(),
        "two records ({} bytes) cost less than the work ({} bytes)",
        journal.len(),
        whole.len()
    );
    // Another run, after a crash cut the last record short, offers the
    // work as the records before it left it.
    std::fs::write(kept.journal(), &journal[..journal.len() - 5]).unwrap();
    let host_dir = runtime.engine.paths.data_dir.clone();
    drop(runtime);
    let (other, other_root) = super::runtime("journal-next");
    let mut other = other;
    other.engine.paths.data_dir = host_dir;
    let mut other = other.remembering(true);
    let offered = other.work.unsaved().next().cloned().expect("offered");
    assert_eq!(offered.id, kept.id);
    other.recover(&offered.id, &mut NoTextures, start);
    let id = after_two.get(first_raster_in(&after_two)).unwrap().id();
    let layer = |arena: &sue_core::Arena| {
        arena
            .get_by_id(id)
            .unwrap()
            .component(ComponentKind::RasterTile2D)
            .and_then(ComponentData::as_raster)
            .cloned()
            .unwrap()
    };
    assert_eq!(layer(&other.engine.world.arena), layer(&after_two));
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&other_root);
}

#[test]
fn an_empty_a4_of_twenty_layers_is_small_and_a_keep_costs_the_interface_little() {
    let (runtime, root) = super::runtime("bounds");
    let mut runtime = runtime.remembering(true);
    // A4 at 350 dpi, twenty empty layers (new layers share nothing, but
    // empty they cost the same; one buffer keeps the test's memory low).
    let empty = sue_core::RasterTile2D::new(2894, 4093, sue_core::PixelFormat::Rgba8).unwrap();
    for index in 0..20 {
        runtime
            .engine
            .world
            .arena
            .spawn(format!("Layer {index}"), empty.clone());
    }
    drop(empty);
    let path = root.join("a4.sue");
    std::fs::create_dir_all(&root).unwrap();
    let started = sue_core::clock::Instant::now();
    runtime.save_project_to(&path).unwrap();
    let full = started.elapsed();
    let size = std::fs::metadata(&path).unwrap().len();
    println!("empty A4, 20 layers: {size} bytes, saved in {full:?}");
    assert!(size < 1 << 20, "{size} bytes");
    // One stroke, then a keep: the interface thread only takes the
    // snapshot and starts the job.
    let handle = runtime
        .engine
        .world
        .arena
        .iter()
        .map(|(handle, _)| handle)
        .next()
        .unwrap();
    let entity = runtime.engine.world.arena.get_mut(handle).unwrap();
    if let Some(ComponentData::RasterTile2D(raster)) =
        entity.component_mut(ComponentKind::RasterTile2D)
    {
        raster.bytes_mut_in([1000, 1000, 40, 40]).unwrap()[1000 * 2894 * 4 + 4000] = 9;
    }
    let started = sue_core::clock::Instant::now();
    runtime.autosave();
    let on_the_interface = started.elapsed();
    assert!(runtime.keeping.is_some(), "the keep runs on a job");
    runtime.wait_jobs();
    println!("a keep after one stroke: {on_the_interface:?} on the interface thread");
    assert!(
        on_the_interface < Duration::from_millis(16),
        "{on_the_interface:?} is more than a frame"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_save_that_ends_while_a_keep_runs_leaves_no_kept_work() {
    let (mut runtime, root) = with_picture("save-during-keep", true);
    paint(&mut runtime, 10, 120);
    // A keep starts and is held; Save is chosen meanwhile and ends first.
    let (go, gate) = std::sync::mpsc::channel();
    runtime.keep_gate = Some(gate);
    runtime.autosave();
    let target = runtime
        .keeping
        .as_ref()
        .map(|(_, autosave)| autosave.clone());
    let target = target.expect("the keep runs on a job");
    let path = root.join("saved.sue");
    runtime.start_save(&path);
    while runtime.saving.is_some() {
        runtime.transfers.poll();
        if !runtime.finish_jobs() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(runtime.keeping.is_some(), "the keep still runs");
    go.send(()).unwrap();
    runtime.wait_jobs();
    // The saved file holds what was kept: nothing is offered as unsaved,
    // now or in the next run, and no kept file is left behind.
    assert!(runtime.work.autosave(&target.id).is_none());
    assert!(runtime.kept.is_none() && runtime.kept_at.is_none());
    assert!(!target.file.exists() && !target.journal().exists());
    assert!(!target.file.with_extension("txt").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn chunks_this_build_does_not_know_survive_saves_and_keeps() {
    let (mut runtime, root) = with_picture("unknown-chunk", true);
    let path = root.join("later.sue");
    let mut file = SueFile::new();
    file.set_arena(&runtime.engine.world.arena);
    let later = sue_core::file::Chunk {
        tag: *b"ZLTR",
        version: 3,
        payload: b"from a later Sue".to_vec(),
    };
    file.set(later.clone());
    std::fs::write(&path, file.to_bytes()).unwrap();
    runtime
        .open_project(&path, &std::fs::read(&path).unwrap())
        .unwrap();
    // A keep starts from the project's file and is held while a save
    // takes the same file.
    paint(&mut runtime, 30, 10);
    let (go, gate) = std::sync::mpsc::channel();
    runtime.keep_gate = Some(gate);
    runtime.autosave();
    runtime.start_save(&path);
    go.send(()).unwrap();
    runtime.wait_jobs();
    let saved = SueFile::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved.chunk(later.tag), Some(&later), "the save kept it");
    // The next keep starts from the saved project's file again.
    paint(&mut runtime, 60, 20);
    runtime.autosave();
    let target = runtime
        .keeping
        .as_ref()
        .map(|(_, autosave)| autosave.clone());
    runtime.wait_jobs();
    let kept = target.expect("a keep ran").load().unwrap();
    assert_eq!(kept.chunk(later.tag), Some(&later), "the keep kept it");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shared_project_refuses_moved_or_deleted_targets_and_updates_after_queued_save() {
    let (mut runtime, root) = with_picture("shared-move", false);
    let path = root.join("book.sue");
    let moved = root.join("backup.sue");
    runtime.save_project_to(&path).unwrap();
    let original = std::fs::read(&path).unwrap();
    runtime.open_project(&path, &original).unwrap();
    let saved = runtime.saved_at;
    paint(&mut runtime, 8, 128);

    let mut changed = original.clone();
    *changed.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &changed).unwrap();
    assert!(runtime.save_project_to(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    std::fs::write(&path, &original).unwrap();
    std::fs::rename(&path, &moved).unwrap();
    assert!(runtime.save_project_to(&path).is_err());
    assert_eq!(runtime.saved_at, saved);
    assert!(!path.exists());
    assert_eq!(std::fs::read(&moved).unwrap(), original);

    // Restoring the original is enough. Our second Save follows our first
    // without a false conflict, even when it was asked for before completion.
    std::fs::rename(&moved, &path).unwrap();
    runtime.start_save(&path);
    paint(&mut runtime, 30, 252);
    runtime.start_save(&path);
    runtime.wait_jobs();
    assert_eq!(
        runtime.saved_at,
        Some(runtime.engine.world.arena.revision())
    );
    assert_eq!(
        runtime.project_stamp,
        Stamp::opened(&path, &std::fs::read(&path).unwrap())
    );

    std::fs::remove_file(&path).unwrap();
    paint(&mut runtime, 48, 73);
    assert!(runtime.save_project_to(&path).is_err());
    assert!(!path.exists());

    // The system's Save As confirmation permits replacing an existing
    // file, even if it has the same path as our old project.
    std::fs::write(&path, &original).unwrap();
    assert!(runtime.save_project_to(&path).is_err());
    runtime.request(
        ShellRequest::Command("file.save_as".into()),
        &mut NoTextures,
        Instant::now(),
    );
    assert!(runtime.answer_pick(&path, &mut NoTextures, Instant::now()));
    assert_ne!(std::fs::read(&path).unwrap(), original);
    runtime.save_project_to(&path).unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn shared_project_recovery_keeps_the_opened_revision_after_a_later_autosave() {
    let (mut first, root) = with_picture("shared-recovery", true);
    // Content sniffing recognizes projects irrespective of their suffix.
    let path = root.join("comic.backup");
    first.save_project_to(&path).unwrap();
    let initial = std::fs::read(&path).unwrap();
    let saved = first.project_stamp;
    paint(&mut first, 20, 47);

    let (mut second, second_root) = runtime("shared-recovery-second");
    second.open_project(&path, &initial).unwrap();
    paint(&mut second, 40, 52);
    second.save_project_to(&path).unwrap();
    let theirs = std::fs::read(&path).unwrap();
    assert_ne!(theirs, initial);
    assert!(first.save_project_to(&path).is_err());
    first.autosave();
    first.wait_jobs();
    paint(&mut first, 50, 190);
    first.autosave();
    first.wait_jobs();
    let data = first.engine.paths.data_dir.clone();
    drop(first);

    let (mut next, next_root) = runtime("shared-recovery-next");
    next.engine.paths.data_dir = data;
    let mut next = next.remembering(true);
    let kept = next.work.unsaved().next().unwrap().clone();
    assert!(saved.is_some());
    assert_eq!(kept.project_stamp, saved);
    next.recover(&kept.id, &mut NoTextures, Instant::now());
    assert_eq!(next.project(), Some(path.as_path()));
    assert!(next.save_project_to(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), theirs);
    assert!(next.saved_at.is_none());

    // The unchanged baseline remains a valid destination without a picker.
    std::fs::write(&path, &initial).unwrap();
    next.save_project_to(&path).unwrap();
    let ours = std::fs::read(&path).unwrap();
    assert_ne!(ours, initial);
    assert_ne!(ours, theirs);
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(second_root);
    let _ = std::fs::remove_dir_all(next_root);
}

#[test]
fn shared_project_unverified_recovery_asks_for_a_destination() {
    let (mut original, root) = with_picture("shared-unverified", true);
    let path = root.join("early.sue");
    original.save_project_to(&path).unwrap();
    let before = std::fs::read(&path).unwrap();
    original.project_stamp = None; // A note kept by an older version.
    paint(&mut original, 80, 220);
    original.autosave();
    original.wait_jobs();
    let data = original.engine.paths.data_dir.clone();
    drop(original);

    let (mut next, next_root) = runtime("shared-unverified-next");
    next.engine.paths.data_dir = data;
    let mut next = next.remembering(true);
    let kept = next.work.unsaved().next().unwrap().clone();
    next.recover(&kept.id, &mut NoTextures, Instant::now());
    let now = Instant::now();
    next.request(
        ShellRequest::Command("file.save".into()),
        &mut NoTextures,
        now,
    );
    assert!(next.pending_pick().is_some());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let fresh = root.join("recovered.sue");
    assert!(next.answer_pick(&fresh, &mut NoTextures, now));
    assert_eq!(next.project(), Some(fresh.as_path()));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(next_root);
}

#[test]
fn shared_project_delayed_picker_cannot_adopt_a_file_renamed_into_place() {
    let (mut artist, root) = with_picture("shared-delayed-picker", false);
    let path = root.join("book");
    artist.save_project_to(&path).unwrap();
    let saved = artist.saved_at;
    paint(&mut artist, 51, 90);
    artist.interactive = true;
    let original = std::fs::read(&path).unwrap();
    for existing in [false, true] {
        let fresh = root.join(if existing { "another.sue" } else { "fresh.sue" });
        let older = root.join("old.sue");
        let mut theirs = original.clone();
        *theirs.last_mut().unwrap() ^= 2;
        std::fs::write(&older, &theirs).unwrap();
        if existing {
            std::fs::write(&fresh, &original).unwrap();
        }
        let (go, gate) = std::sync::mpsc::channel();
        let blocked = artist
            .destination_checks
            .get_or_insert_with(|| sue_core::JobPool::new(1))
            .spawn("hold picker worker", move |_| {
                gate.recv().unwrap();
                Ok(())
            });
        artist.request(
            ShellRequest::Picked {
                pick: FilePick::save(None, "save-project", "Save As", "project.sue"),
                path: fresh.clone(),
            },
            &mut NoTextures,
            Instant::now(),
        );
        if existing {
            std::fs::rename(&fresh, root.join("moved.sue")).unwrap();
        }
        std::fs::rename(&older, &fresh).unwrap();
        go.send(()).unwrap();
        blocked.wait().unwrap();
        artist.wait_jobs();
        assert_eq!(std::fs::read(&fresh).unwrap(), theirs);
        assert_eq!(artist.project(), Some(path.as_path()));
        assert_eq!(artist.saved_at, saved);
        assert!(artist.shell.message().is_some_and(|(_, error)| error));
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn shared_project_picker_protects_new_and_existing_destinations_while_saving() {
    let (mut runtime, root) = with_picture("shared-picked", false);
    let path = root.join("book.sue");
    runtime.save_project_to(&path).unwrap();
    let saved = runtime.saved_at;
    paint(&mut runtime, 18, 199);
    let fresh = root.join("picked.sue");

    // Real worker saves, with the scripted picker supplying the choice.
    // The barrier orders the competing write after the picker probe.
    runtime.interactive = true;
    for target in [&fresh, &path] {
        let (go, gate) = std::sync::mpsc::channel();
        runtime.save_gate = Some(gate);
        runtime.request(
            ShellRequest::Picked {
                pick: FilePick::save(None, "save-project", "Save As", "project.sue"),
                path: target.clone(),
            },
            &mut NoTextures,
            Instant::now(),
        );
        assert!(runtime.is_saving());
        runtime
            .destination_checks
            .as_ref()
            .unwrap()
            .spawn("barrier", |_| Ok(()))
            .wait()
            .unwrap();
        let mut theirs = std::fs::read(&path).unwrap();
        *theirs.last_mut().unwrap() ^= 1;
        std::fs::write(target, &theirs).unwrap();
        go.send(()).unwrap();
        runtime.wait_jobs();
        assert_eq!(std::fs::read(target).unwrap(), theirs);
        assert_eq!(runtime.project(), Some(path.as_path()));
        assert_eq!(runtime.saved_at, saved);
    }
    runtime.interactive = false;
    let changed = std::fs::read(&path).unwrap();
    assert!(runtime.save_project_to(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), changed);
    runtime.request(
        ShellRequest::Command("file.save_as".into()),
        &mut NoTextures,
        Instant::now(),
    );
    assert!(runtime.answer_pick(&path, &mut NoTextures, Instant::now()));
    assert_ne!(std::fs::read(&path).unwrap(), changed);
    assert_eq!(
        runtime.saved_at,
        Some(runtime.engine.world.arena.revision())
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_save_that_fails_in_place_is_listed_as_failed() {
    let (mut runtime, root) = with_picture("save-fails-in-place", false);
    let path = root.join("failed.sue");
    runtime.fail_save_after = Some(10);
    assert!(runtime.save_project_to(&path).is_err());
    assert!(!path.exists());
    let transfer = runtime.transfers.list().first().unwrap();
    assert_eq!(transfer.label, "failed.sue");
    assert!(
        matches!(transfer.state, sue_wm::TransferState::Failed(_)),
        "{:?}",
        transfer.state
    );
    assert_eq!(runtime.project(), None);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn recovery_points_in_the_menu_keep_dirty_paint_and_restore_a_separate_copy() {
    let (runtime, root) = runtime("recovery-points-dialog");
    last_canvas(&root, 144, 144);
    let mut driver = PaintDriver::with(runtime.remembering(true), root);
    let center = paint_middle(&driver.runtime);
    driver.drag(
        center,
        center + vec2(42.0, 18.0),
        egui::PointerButton::Primary,
    );
    driver.settle(10);
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let dirty = |runtime: &Runtime| {
        runtime
            .applets
            .get(&paint)
            .unwrap()
            .unsaved(&runtime.engine.world.arena)
    };
    let unsaved = dirty(&driver.runtime);
    assert_eq!(unsaved.len(), 1, "the stroke needs saving");
    let cursor = driver.runtime.engine.history.cursor();
    driver
        .runtime
        .request(ShellRequest::SueMenu, &mut NoTextures, driver.now);
    assert!(
        driver
            .runtime
            .with_shell(&mut NoTextures, driver.now, |shell, io, now| {
                shell.sue_menu_pick(&["Recovery Points"], io, now)
            })
    );
    driver.settle(5);
    assert!(driver.rect_of("Create Recovery Point").is_some());
    let create = driver.rect_of("Create Recovery Point");
    driver.step(vec![egui::Event::Text("Pencil sketch".to_owned())]);
    driver.settle(2);
    assert!(
        driver.rect_of("Pencil sketch").is_some(),
        "the name receives focus"
    );
    assert_eq!(
        driver.rect_of("Create Recovery Point"),
        create,
        "the dialog stays put when the button becomes enabled"
    );
    driver.click_text("Create Recovery Point");
    assert!(
        driver.rect_of("Create Recovery Point").is_none(),
        "create closes the dialog"
    );
    driver.runtime.wait_jobs();
    assert_eq!(dirty(&driver.runtime), unsaved);
    assert_eq!(driver.runtime.engine.history.cursor(), cursor);
    assert_eq!(driver.runtime.project(), None);
    assert_eq!(driver.runtime.saved_at, None);
    let points = driver
        .runtime
        .work
        .recovery_points()
        .unwrap()
        .list()
        .unwrap()
        .0;
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].name(), "Pencil sketch");
    // The same list is available after leaving Paint.
    driver
        .runtime
        .request(ShellRequest::Hub, &mut NoTextures, driver.now);
    driver
        .runtime
        .request(ShellRequest::RecoveryPoints, &mut NoTextures, driver.now);
    driver.settle(6);
    driver.click_text("Pencil sketch");
    driver.click_text("Save a Copy...");
    let copy = driver.root.join("Separate.sue");
    assert!(
        driver
            .runtime
            .answer_pick(&copy, &mut NoTextures, driver.now)
    );
    driver.runtime.wait_jobs();
    assert!(copy.exists());
    assert_eq!(driver.runtime.project(), None);
    assert_eq!(dirty(&driver.runtime), unsaved);
    assert_eq!(driver.runtime.work.recent().next().unwrap().path, copy);
}

#[test]
fn recovery_points_keep_the_requested_revision_unknown_chunks_and_journal() {
    let (mut runtime, root) = with_picture("recovery-points-copy", true);
    let original = root.join("canvas.sue");
    let chunk = sue_core::file::Chunk {
        tag: *b"FUTR",
        version: 5,
        payload: vec![1, 2, 3],
    };
    std::sync::Arc::make_mut(&mut runtime.project_file).set(chunk.clone());
    runtime.save_project_to(&original).unwrap();
    let bytes = std::fs::read(&original).unwrap();
    let saved = runtime.saved_at;
    paint(&mut runtime, 8, 104);
    runtime.autosave();
    runtime.wait_jobs();
    let own = runtime.work.own_id(0);
    let kept = runtime.kept_at;
    let snapshot = runtime.engine.world.arena.clone();
    let timestamp = Instant::now();
    runtime.request(
        ShellRequest::CreateRecoveryPoint("Ink".into()),
        &mut NoTextures,
        timestamp,
    );
    paint(&mut runtime, 24, 200);
    runtime.wait_jobs();
    assert_eq!(runtime.saved_at, saved);
    assert_eq!(runtime.kept_at, kept);
    assert!(runtime.work.autosave(&own).unwrap().file.exists());
    assert_eq!(runtime.work.own_id(0), own);
    let store = runtime.work.recovery_points().unwrap();
    let id = store.list().unwrap().0[0].id;
    for destination in [&original, &root.join("recovered.sue")] {
        runtime.request(
            ShellRequest::CopyRecoveryPoint(id),
            &mut NoTextures,
            timestamp,
        );
        assert!(runtime.answer_pick(destination, &mut NoTextures, timestamp));
        runtime.wait_jobs();
    }
    assert_eq!(runtime.project(), Some(original.as_path()));
    assert_eq!(std::fs::read(&original).unwrap(), bytes);
    let file = SueFile::from_bytes(&std::fs::read(root.join("recovered.sue")).unwrap()).unwrap();
    assert_eq!(file.chunk(chunk.tag), Some(&chunk));
    assert!(file.chunk(THUMBNAIL).is_some());
    let restored = file.arena(&sue_model::registry()).unwrap();
    let layer = |arena: &sue_core::Arena| {
        arena
            .get(first_raster_in(arena))
            .unwrap()
            .component(ComponentKind::RasterTile2D)
            .and_then(ComponentData::as_raster)
            .cloned()
            .unwrap()
    };
    assert_eq!(layer(&restored), layer(&snapshot));
    assert_ne!(layer(&restored), layer(&runtime.engine.world.arena));
    // A normal save arriving while a point runs still follows it.
    runtime.create_point("Color");
    runtime.start_save(&original);
    assert_eq!(
        runtime.save_next.as_ref().map(|next| &next.path),
        Some(&original)
    );
    runtime.wait_jobs();
    assert_eq!(
        runtime.saved_at,
        Some(runtime.engine.world.arena.revision())
    );
    assert_eq!(
        store.list().unwrap().0[1].id,
        id,
        "a normal save retains both points"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn recovery_points_refuse_running_saves_and_do_not_consume_work_on_io_failure() {
    let (mut runtime, root) = with_picture("recovery-points-busy", true);
    let original = root.join("original.sue");
    let (go, gate) = std::sync::mpsc::channel();
    runtime.save_gate = Some(gate);
    runtime.start_save(&original);
    runtime.create_point("During save");
    assert!(runtime.recovery_job.is_none());
    assert!(runtime.shell.message().unwrap().1);
    go.send(()).unwrap();
    runtime.wait_jobs();
    let saved = runtime.saved_at;
    paint(&mut runtime, 8, 80);
    let folder = runtime.work.dir().unwrap().join("points");
    std::fs::write(&folder, b"unrelated file").unwrap();
    runtime.create_point("Fail here");
    runtime.wait_jobs();
    assert_eq!(std::fs::read(&folder).unwrap(), b"unrelated file");
    assert!(runtime.shell.message().unwrap().1);
    assert_eq!(runtime.saved_at, saved);
    assert_ne!(
        runtime.saved_at,
        Some(runtime.engine.world.arena.revision())
    );
    assert_eq!(runtime.project(), Some(original.as_path()));
    let _ = std::fs::remove_dir_all(&root);
}
