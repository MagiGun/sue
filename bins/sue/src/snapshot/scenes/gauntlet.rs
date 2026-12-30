//! Small offscreen review set. These are real pointer events on the
//! same workspace that opens for a new user.
use super::super::Tour;
use egui::{Event, Modifiers, PointerButton, Pos2, vec2};

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    tour.camera.size = [1366, 768];
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("tool.pick.pen");
    tour.settle();
    tour.shoot("laptop")?;
    let tab = |name: &str| {
        sue_wm::dock::tab_place(&tour.camera.ctx, name)
            .map(|rect| rect.center())
            .ok_or_else(|| format!("missing tab {name}"))
    };
    let from = tab("history")?;
    let dest = tab("sub_tool")? + vec2(24.0, 70.0);
    tour.camera.input.push(vec![Event::PointerMoved(from)]);
    tour.camera.input.push(vec![press(from, true)]);
    for step in 1..=6 {
        tour.camera.input.push(vec![Event::PointerMoved(
            from.lerp(dest, step as f32 / 6.0),
        )]);
    }
    let frames = tour.camera.input.len();
    tour.shoot_entering("dock-preview", frames)?;
    tour.camera.input.push(vec![press(dest, false)]);
    tour.camera
        .input
        .push(vec![Event::PointerMoved(egui::pos2(700.0, 420.0))]);
    tour.settle();
    tour.shoot("dock-released")?;
    tour.paint_command("layer.new");
    tour.paint_command("layer.new");
    tour.paint_command("edit.undo");
    tour.paint_command("layer.new");
    tour.settle();
    tour.shoot("history-fork")?;
    tour.paint_command("edit.undo");
    tour.settle();
    let graph = super::paint_handles::shown(tour, "mark.history.branches")
        .ok_or("Missing history picker")?;
    tour.camera.click(graph);
    tour.shoot_entering("history-graph", 10)?;
    tour.camera.click(graph);
    tour.settle();
    tour.paint_command("edit.redo");
    tour.settle();
    tour.paint_command("layer.new.pattern");
    tour.shoot_entering("pattern-editor", 10)?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    tour.paint_go(&["dialog/pressure"]);
    tour.shoot("pen-diagnostics")?;
    tour.paint_go(&["dialog/close"]);
    super::paint_at_rest(tour);
    tour.camera.size = [1920, 1080];
    tour.settle();
    tour.shoot("desktop")
}

/// A fixed number of frames also captures dialogs with a blinking caret.
pub(super) fn tools(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    tour.camera.size = [1366, 768];
    super::open_paint(tour);
    super::paint_at_rest(tour);
    tour.paint_command("tool.pick.pen");
    tour.shoot_entering("laptop", 14)?;
    tour.paint_command("window.workspace.manage");
    tour.shoot_entering("workspaces", 16)?;
    tour.paint_go(&["dialog/close"]);
    tour.paint_command("window.workspace.preset.concept_art");
    tour.shoot_entering("concept", 14)?;
    tour.paint_command("window.workspace.back");
    tour.paint_command("sub_tool.find");
    tour.shoot_entering("find", 16)?;
    tour.camera
        .input
        .push(vec![Event::Text("pressure".to_owned())]);
    tour.shoot_entering("pressure-search", 7)?;
    let esc = |pressed| Event::Key {
        key: egui::Key::Escape,
        physical_key: Some(egui::Key::Escape),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    tour.camera.input.push(vec![esc(true)]);
    tour.camera.input.push(vec![esc(false)]);
    tour.settle();
    tour.request(sue_wm::ShellRequest::RecoveryPoints);
    tour.shoot_entering("recovery", 16)
}

/// A script imported across two pages, with the same draft and print
/// controls an artist can open from the menus.
pub(super) fn publishing(tour: &mut Tour<'_>) -> Result<(), String> {
    if let Some(path) = std::env::var_os("SUE_TEST_ACTIONS") {
        tour.camera.size = [1366, 820];
        super::open_paint(tour);
        tour.settle();
        let path = std::path::PathBuf::from(path);
        for (purpose, file) in [
            ("open", path.with_file_name("reference.png")),
            ("auto-import", path),
        ] {
            tour.request(ShellRequest::Picked {
                pick: FilePick::open(Some(tour.paint.clone()), purpose, "Open"),
                path: file,
            });
            tour.settle();
        }
        tour.paint_command("view.fit");
        tour.paint_go(&["extras/show/auto_action"]);
        tour.settle();
        tour.runtime.shell.clear_notices();
        if std::env::var_os("SUE_TEST_BATCH").is_some() {
            tour.paint_command("story.add");
            tour.settle();
            tour.paint_command("story.first");
            tour.settle();
            for _ in 0..3 {
                tour.paint_command("story.duplicate_page");
                tour.settle();
            }
            tour.paint_command("story.first");
            tour.settle();
            tour.runtime.shell.clear_notices();
            tour.paint_command("auto.preview");
            tour.shoot_entering("batch-steps", 12)?;
            click(tour, "Story pages")?;
            return tour.shoot_entering("batch-pages", 12);
        }
        tour.paint_command("auto.preview");
        return tour.shoot_entering("studies", 15);
    }
    if std::env::var_os("SUE_TEST_ANIMATION").is_some() {
        return animation_tools(tour);
    }
    use super::paint_dialogs::click;
    use sue_wm::{FilePick, ShellRequest};

    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1200, 1600)
        });
    tour.camera.size = [1366, 768];
    super::open_paint(tour);
    super::paint_at_rest(tour);
    tour.paint_command("view.profile_settings");
    tour.shoot_entering("proof", 16)?;
    if let Some(path) = std::env::var_os("SUE_TEST_CMYK_ICC") {
        tour.request(ShellRequest::Picked {
            pick: FilePick::open(Some(tour.paint.clone()), "press-profile", "CMYK"),
            path: path.into(),
        });
        tour.shoot_entering("press", 12)?;
        click(tour, "Use CMYK for Print, PDF, TIFF and Photoshop files")?;
        click(tour, "OK")?;
        tour.paint_command("file.print_settings");
        tour.shoot_entering("print", 16)?;
    }
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    tour.paint_command("story.add");
    tour.paint_command("story.first");
    tour.settle();
    let path = tour.home.join("story-draft.txt");
    std::fs::write(&path,
        "Where did you leave the kite?\nBy the old red bridge.\n\u{c}\nThe red bridge is gone.\nThen we'd better start running."
    ).map_err(|e| e.to_string())?;
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(tour.paint.clone()), "story-text", "Batch Import Text"),
        path,
    });
    tour.settle();
    if std::env::var_os("SUE_TEST_STORY_SAMPLES").is_some() {
        book_samples(tour)?;
        tour.paint_command("file.print_settings");
        tour.shoot_entering("print-current", 12)?;
        click(tour, "Print all 2 pages")?;
        tour.shoot_entering("print-story", 12)?;
        tour.paint_go(&["dialog/close"]);
        tour.settle();
    }
    for (command, shot) in [
        ("file.preflight", "book-checks"),
        ("file.export.webtoon", "reader"),
        ("story.lettering", "lettering-styles"),
    ] {
        tour.paint_command(command);
        tour.shoot_entering(shot, 16)?;
        tour.paint_go(&["dialog/close"]);
        tour.settle();
    }
    tour.paint_command("story.editor");
    tour.shoot_entering("lettering", 16)?;
    click(tour, "Find exact text")?;
    tour.camera.input.push(vec![Event::Text("red".to_owned())]);
    tour.settle();
    click(tour, "Replace with")?;
    tour.camera
        .input
        .push(vec![Event::Text("stone".to_owned())]);
    tour.settle();
    click(tour, "Replace all")?;
    tour.shoot_entering("changes", 8)?;
    click(tour, "Language drafts")?;
    tour.shoot_entering("languages", 12)?;
    if std::env::var_os("SUE_TEST_STORY_SAMPLES").is_some() {
        tour.paint_go(&["dialog/close"]);
        tour.settle();
        let index = tour.dir.join("book").join("The bridge.cmc");
        if index.is_file() {
            tour.request(ShellRequest::Picked {
                pick: FilePick::open(Some(tour.paint.clone()), "comic-pages", "Open Comic Pages"),
                path: index,
            });
            let start = sue_core::clock::Instant::now();
            loop {
                tour.settle();
                if tour
                    .runtime
                    .engine
                    .world
                    .arena
                    .iter()
                    .any(|(_, e)| e.property("sue.paint.clip_import").is_some())
                {
                    break;
                }
                if start.elapsed() > std::time::Duration::from_secs(30) {
                    return Err("Comic did not open".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            tour.runtime.shell.clear_notices();
            tour.shoot_entering("comic-pages", 14)?;
            tour.paint_command("file.import_report");
            tour.shoot_entering("report", 14)?;
        }
    }
    Ok(())
}

fn book_samples(tour: &mut Tour<'_>) -> Result<(), String> {
    use sue_wm::{FilePick, ShellRequest};

    let dir = tour.dir.join("book");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let arena = &tour.runtime.engine.world.arena;
    let story = arena
        .iter()
        .find(|(_, e)| e.class() == sue_paint::story::STORY)
        .ok_or("No story")?
        .1
        .id();
    for (index, page) in sue_paint::story::pages(arena, story)
        .into_iter()
        .enumerate()
    {
        std::fs::write(
            dir.join(format!("page{:04}.clip", index + 1)),
            sue_paint::clip_io::encode(arena, page)?,
        )
        .map_err(|e| e.to_string())?;
    }
    tour.runtime.save_project_to(&dir.join("The bridge.sue"))?;
    std::fs::copy(tour.home.join("story-draft.txt"), dir.join("Script.txt"))
        .map_err(|e| e.to_string())?;
    for (purpose, file) in [
        ("book-pdf", "The bridge.pdf"),
        ("book-epub", "The bridge.epub"),
    ] {
        let path = dir.join(file);
        tour.request(ShellRequest::Picked {
            pick: FilePick::save(Some(tour.paint.clone()), purpose, "Export", file),
            path: path.clone(),
        });
        let start = sue_core::clock::Instant::now();
        while tour.runtime.transfers.poll() {
            if start.elapsed() > std::time::Duration::from_secs(60) {
                return Err(format!("timeout exporting {file}"));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if !path.is_file() {
            return Err(format!("failed to export {file}"));
        }
    }
    tour.runtime.shell.clear_notices();
    Ok(())
}

fn animation_tools(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1366, 820];
    let bounce = tour
        .runtime
        .with_context(
            &mut tour.camera.painter,
            tour.camera.now,
            super::readme_art::bounce,
        )
        .ok_or("Cannot create the cel example")?;
    super::open_paint(tour);
    tour.settle();
    {
        tour.request(sue_wm::ShellRequest::OpenIn {
            entity: bounce,
            applet: tour.paint.clone(),
        });
        tour.settle();
    }
    tour.paint_command("window.timeline");
    tour.paint_command("anim.first");
    tour.paint_command("view.fit");
    tour.settle();
    for step in [0, 4, 4] {
        for _ in 0..step {
            tour.paint_command("anim.next");
        }
        tour.paint_command("anim.storyboard.add");
        tour.settle();
    }
    tour.paint_command("anim.first");
    tour.runtime.shell.clear_notices();
    tour.settle();
    tour.runtime.save_project_to(&tour.dir.join("Bounce.sue"))?;
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("timeline", 12)?;
    tour.paint_command("anim.storyboard");
    tour.shoot_entering("board", 14)?;
    tour.paint_go(&["dialog/close"]);
    tour.settle();
    // Use an independent layer outside the folder of individual cels.
    for _ in 0..16 {
        tour.paint_command("layer.select_below");
    }
    tour.paint_command("layer.new.raster_top");
    tour.settle();
    tour.paint_command("anim.key.layer");
    for _ in 0..8 {
        tour.paint_command("anim.next");
    }
    tour.paint_command("anim.key.layer");
    tour.settle();
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            use sue_paint::anim::motion::{self, Ease};
            let layer = cx
                .world
                .arena
                .iter()
                .find_map(|(_, e)| motion::keyframes_on(e).then_some(e.id()))
                .ok_or("No keyed layer")?;
            for (frame, x) in [(4, 78.), (8, -32.)] {
                let at = sue_core::Time::from_frames(frame, sue_core::Rate::new(12, 1));
                let edit = motion::key(
                    &cx.world.arena,
                    layer,
                    at,
                    &[(motion::POSITION_X, x)],
                    Ease::Smooth,
                );
                cx.apply(sue_wm::ArenaEdit(edit))
                    .map_err(|e| e.to_string())?;
            }
            Ok::<(), String>(())
        })?;
    tour.paint_command("anim.first");
    tour.settle();
    tour.paint_command("anim.graph");
    tour.shoot_entering("curves", 12)?;
    tour.paint_command("anim.motion");
    tour.shoot_entering("presets", 12)
}
