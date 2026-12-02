//! Sue START: where Sue opens, the recent projects (a gone file greyed,
//! Remove at once, kept work brought back), pages over it, the keys that
//! still make and open files there, and what a run remembers.

use super::*;
use sue_wm::HubRow;

/// Frames with one key pressed in the first.
fn press(
    runtime: &mut Runtime,
    ctx: &egui::Context,
    start: Instant,
    pressed: egui::Key,
    modifiers: egui::Modifiers,
) {
    frames(runtime, ctx, vec2(1440.0, 900.0), start, |frame| {
        if frame == 0 {
            vec![key(pressed, modifiers)]
        } else {
            Vec::new()
        }
    });
}

/// A small PNG at `path`.
fn png(path: &Path) {
    let pixels = vec![200_u8; 4 * 4 * 4];
    std::fs::write(path, sue_io::encode_png_rgba(4, 4, &pixels).unwrap()).unwrap();
}

#[test]
fn sue_opens_in_the_workspace_with_nothing_recent_and_on_start_with_recents() {
    let (host, root) = temp_host("start-boot");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    let boot = || {
        Runtime::new(Engine::boot(&host).unwrap())
            .unwrap()
            .remembering(true)
    };
    // A first start: nothing recent, so the workspace and its empty page
    // with New and Open, never an empty Sue START.
    let mut runtime = boot();
    frame_with(&mut runtime, &ctx, start, Vec::new());
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert!(runtime.shell.reveal() > 0.999, "already in place");
    std::fs::create_dir_all(&root).unwrap();
    let photo = root.join("photo.png");
    png(&photo);
    runtime.request(
        ShellRequest::OpenFile(photo.clone()),
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.shutdown();
    // With a recent project Sue opens on Sue START, which lists it.
    let mut runtime = boot();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    assert!(hub_row(&runtime, &HubRow::Open(photo.clone())).is_some());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pages_slide_in_over_start_and_back_out() {
    let (mut runtime, root) = runtime("page-motion");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    // New, Picture, Square Post: Sue Paint makes it and opens on it,
    // coming in over Sue START.
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert!(runtime.shell.reveal() < 0.01, "it starts on Sue START");
    let opening = frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(opening > 10, "coming in takes a moment ({opening} frames)");
    assert!(runtime.shell.reveal() > 0.999);
    assert!(
        runtime
            .engine
            .world
            .arena
            .iter()
            .any(|(_, entity)| sue_model::picture::is_picture(entity)),
        "the picture was made"
    );

    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    assert!(runtime.shell.hub_open(), "leaving starts at once");
    let closing = frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(closing > 10, "going out takes a moment ({closing})");
    assert!(runtime.shell.reveal() < 0.001);

    // With instant transitions the same trip takes a frame or two.
    runtime
        .engine
        .history
        .apply(
            &mut runtime.engine.world,
            RiceEdit(sue_rice::SetRiceValue::new(
                "motion.instant_transitions",
                sue_rice::RiceValue::Bool(true),
            )),
        )
        .unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(ShellRequest::Open(paint), &mut NoTextures, start);
    for frame in 0..2 {
        frame_with(
            &mut runtime,
            &ctx,
            start + Duration::from_millis(8 * frame),
            Vec::new(),
        );
    }
    assert!(
        runtime.shell.reveal() > 0.999,
        "instant transitions snap in a frame or two"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn start_lists_recent_projects_greys_gone_ones_and_brings_kept_work_back() {
    let (host, root) = temp_host("start-lists");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    let boot = || {
        Runtime::new(Engine::boot(&host).unwrap())
            .unwrap()
            .remembering(true)
    };
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let pictures = |runtime: &Runtime| {
        runtime
            .engine
            .world
            .arena
            .iter()
            .filter(|(_, entity)| sue_model::picture::is_picture(entity))
            .count()
    };
    let to_start = |runtime: &mut Runtime| {
        runtime.request(ShellRequest::Hub, &mut NoTextures, start);
        frames(runtime, &ctx, size, start, |_| Vec::new());
    };
    let mut runtime = boot();
    to_start(&mut runtime);
    assert!(runtime.shell.hub_rows().is_empty(), "nothing yet");

    // A picture opened from a file goes first among the recent projects.
    std::fs::create_dir_all(&root).unwrap();
    let photo = root.join("photo.png");
    png(&photo);
    runtime.request(
        ShellRequest::OpenFile(photo.clone()),
        &mut NoTextures,
        start,
    );
    // A picture made in Sue Paint and saved as a project comes before it.
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    let album = root.join("album.sue");
    runtime.save_project_to(&album).unwrap();
    // A second picture, never saved, is kept at quit.
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    assert_eq!(pictures(&runtime), 3);
    runtime.shutdown();

    // The next start opens on Sue START with all three, newest first.
    let mut runtime = boot();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    let kept = runtime.work().unsaved().next().cloned().unwrap();
    let cards: Vec<HubRow> = runtime
        .shell
        .hub_rows()
        .iter()
        .map(|(row, _)| row.clone())
        .filter(|row| !matches!(row, HubRow::Remove(_)))
        .collect();
    // Newest first: the album was saved after the photo was opened.
    assert_eq!(cards.len(), 3, "{cards:?}");
    let at = |row: &HubRow| cards.iter().position(|card| card == row).unwrap();
    assert!(at(&HubRow::Open(album.clone())) < at(&HubRow::Open(photo.clone())));
    assert!(cards.contains(&HubRow::Recover(kept.id.clone())));
    assert!(
        hub_row(&runtime, &HubRow::Remove(photo.clone())).is_some(),
        "a recent project has a Remove"
    );

    // A recent project whose file is gone stays, greyed: a click opens
    // nothing, and its Remove takes it off the list at once, with no
    // question and no file touched.
    std::fs::remove_file(&photo).unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let card = hub_row(&runtime, &HubRow::Open(photo.clone())).unwrap();
    frames(
        &mut runtime,
        &ctx,
        size,
        start,
        click_at(card.center_top() + vec2(0.0, 30.0)),
    );
    assert!(runtime.shell.hub_open(), "a gone file opens nothing");
    let remove = hub_row(&runtime, &HubRow::Remove(photo.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(remove.center()));
    assert!(!runtime.work().recent().any(|file| file.path == photo));
    assert!(hub_row(&runtime, &HubRow::Open(photo.clone())).is_none());
    // Remove only forgets: a file that is there stays on disk.
    let remove = hub_row(&runtime, &HubRow::Remove(album.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(remove.center()));
    assert!(!runtime.work().recent().any(|file| file.path == album));
    assert!(album.exists(), "the file itself is never touched");

    // A click on the kept work's card brings it back in Sue Paint, every
    // picture, and the project it belongs to.
    let card = hub_row(&runtime, &HubRow::Recover(kept.id.clone())).unwrap();
    frames(
        &mut runtime,
        &ctx,
        size,
        start,
        click_at(card.center_top() + vec2(0.0, 30.0)),
    );
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert_eq!(pictures(&runtime), 3);
    assert_eq!(runtime.project(), Some(album.as_path()));
    assert_eq!(runtime.work().unsaved().count(), 0, "it is this run's now");
    runtime.save_project_to(&album).unwrap();
    assert!(!kept.file.exists(), "saved, it is let go");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn runs_that_do_not_remember_leave_no_trace() {
    let (mut runtime, root) = runtime("no-trace");
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("story.sue");
    runtime.request(
        ShellRequest::Create {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        Instant::now(),
    );
    runtime.save_project_to(&path).unwrap();
    runtime.shutdown();
    assert!(!runtime.engine.paths.data_dir.join("work").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn open_at_launch_pins_the_workspace_and_the_pin_undoes() {
    let (host, root) = temp_host("pin");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let mut runtime = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    frame_with(&mut runtime, &ctx, start, Vec::new());
    let pinned = |runtime: &Runtime| {
        runtime
            .engine
            .world
            .rice
            .get_str(sue_wm::PIN_KEY)
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(pinned(&runtime), "", "nothing pinned");
    // Sue's own history is the one in front on Sue START.
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, vec2(1440.0, 900.0), start, |_| {
        Vec::new()
    });
    runtime.request(
        ShellRequest::Pin(Some(AppletId::new(sue_paint::ID).unwrap())),
        &mut NoTextures,
        start,
    );
    assert_eq!(pinned(&runtime), sue_paint::ID);
    // One undo step, like any other change.
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::Z,
        egui::Modifiers::COMMAND,
    );
    assert_eq!(pinned(&runtime), "");
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::Y,
        egui::Modifiers::COMMAND,
    );
    assert_eq!(pinned(&runtime), sue_paint::ID);
    let rice = std::fs::read_to_string(runtime.engine.rice_path()).unwrap();
    assert!(rice.contains("pinned = \"sue-paint\""), "{rice}");
    // Started again, Sue opens straight into the workspace, in place.
    let mut again = Runtime::new(Engine::boot(&host).unwrap()).unwrap();
    frame_with(&mut again, &ctx, start, Vec::new());
    assert_eq!(
        again.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert!(again.shell.reveal() > 0.999, "no trip through Sue START");
    // A pin to a studio that is not registered (Sue Writer, waiting to
    // be folded into Sue) is no pin: Sue opens as if nothing were pinned.
    again.request(
        ShellRequest::Pin(Some(AppletId::new(sue_writer::ID).unwrap())),
        &mut NoTextures,
        start,
    );
    assert_eq!(
        sue_wm::pinned(&again.engine.world.rice, &again.applets),
        None
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ctrl_n_and_ctrl_o_still_make_and_open_files_on_start() {
    let (mut runtime, root) = runtime("start-keys");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    // Ctrl+O asks the system's open dialog.
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::O,
        egui::Modifiers::COMMAND,
    );
    std::fs::create_dir_all(&root).unwrap();
    let photo = root.join("photo.png");
    png(&photo);
    assert!(
        runtime.answer_pick(&photo, &mut NoTextures, start),
        "Ctrl+O asked for a file"
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    // Ctrl+N goes into the workspace and asks for a new canvas there.
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::N,
        egui::Modifiers::COMMAND,
    );
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// One frame with no input, `dt` seconds after the last; returns how long
/// egui asks to wait before the next.
fn idle_frame(
    runtime: &mut Runtime,
    ctx: &egui::Context,
    size: egui::Vec2,
    now: Instant,
) -> Duration {
    let time = ctx.input(|input| input.time) + 0.016;
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
        time: Some(time),
        ..egui::RawInput::default()
    };
    let output = ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map_or(Duration::ZERO, |viewport| viewport.repaint_delay)
}

#[test]
fn an_idle_start_asks_for_no_frame() {
    let (host, root) = temp_host("start-idle");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    std::fs::create_dir_all(&root).unwrap();
    let photo = root.join("photo.png");
    png(&photo);
    let mut runtime = Runtime::new(Engine::boot(&host).unwrap())
        .unwrap()
        .remembering(true);
    runtime.request(
        ShellRequest::OpenFile(photo.clone()),
        &mut NoTextures,
        start,
    );
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    while runtime.shell.hub_working() {
        std::thread::sleep(Duration::from_millis(5));
    }
    // The pointer crosses a card and leaves: its hover fades in and out,
    // asking for frames while it moves, then nothing moves.
    let card = hub_row(&runtime, &HubRow::Open(photo.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, |frame| match frame {
        0 => vec![egui::Event::PointerMoved(card.center())],
        _ => Vec::new(),
    });
    let mut gone = vec![egui::Event::PointerGone];
    let mut delay = Duration::ZERO;
    for _ in 0..120 {
        let time = ctx.input(|input| input.time) + 0.016;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, size)),
            time: Some(time),
            events: std::mem::take(&mut gone),
            ..egui::RawInput::default()
        };
        let output = ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, start));
        delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::ZERO, |viewport| viewport.repaint_delay);
        if delay == Duration::MAX {
            break;
        }
    }
    assert_eq!(delay, Duration::MAX, "the idle Sue START asks for no frame");
    assert_eq!(idle_frame(&mut runtime, &ctx, size, start), Duration::MAX);
    assert!(!matches!(
        runtime.pacing(start + Duration::from_secs(60)),
        FramePacing::Animate { .. }
    ));
    let _ = std::fs::remove_dir_all(&root);
}
