//! Sue START: where Sue opens, the recent projects (a gone file greyed,
//! Remove at once, kept work brought back), pages over it, the keys that
//! still make and open files there, the side bar of buttons, and what a
//! run remembers.

use super::*;
use sue_wm::{HubRow, StartButton};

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
    assert!(!runtime.shell.hub_open(), "already in place");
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
fn pages_open_over_start_and_leave_at_once() {
    let (mut runtime, root) = runtime("page-motion");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    let paint = AppletId::new(sue_paint::ID).unwrap();
    // New, Picture, Square Post: Sue Paint makes it and opens on it at
    // once.
    runtime.request(
        ShellRequest::Create {
            applet: paint.clone(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert!(!runtime.shell.hub_open(), "it is in place at once");
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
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
    assert!(runtime.shell.hub_open(), "it leaves at once");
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
        .filter(|row| !matches!(row, HubRow::Remove(_) | HubRow::Discard(_)))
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
    let order = |runtime: &Runtime| -> Vec<std::path::PathBuf> {
        runtime
            .work()
            .recent()
            .map(|file| file.path.clone())
            .collect()
    };
    let listed = order(&runtime);
    let remove = hub_row(&runtime, &HubRow::Remove(album.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(remove.center()));
    assert!(!runtime.work().recent().any(|file| file.path == album));
    assert!(album.exists(), "the file itself is never touched");
    // Its notice names it and its Undo puts it back where it stood.
    assert!(
        runtime
            .shell
            .message()
            .is_some_and(|(text, _)| text.contains("album.sue")),
        "{:?}",
        runtime.shell.message()
    );
    let undo = runtime
        .shell
        .undo_notice_rects()
        .and_then(|rects| rects.action)
        .expect("the notice offers Undo");
    frames(&mut runtime, &ctx, size, start, click_at(undo.center()));
    assert_eq!(order(&runtime), listed, "back in its place");
    assert!(hub_row(&runtime, &HubRow::Open(album.clone())).is_some());
    let remove = hub_row(&runtime, &HubRow::Remove(album.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(remove.center()));
    assert!(!runtime.work().recent().any(|file| file.path == album));

    // The kept work's Discard throws it away at once; its notice's Undo
    // brings it back.
    let discard = hub_row(&runtime, &HubRow::Discard(kept.id.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(discard.center()));
    assert_eq!(runtime.work().unsaved().count(), 0, "discarded");
    assert!(hub_row(&runtime, &HubRow::Recover(kept.id.clone())).is_none());
    assert!(runtime.shell.hub_open(), "discarding opens nothing");
    let undo = runtime
        .shell
        .undo_notice_rects()
        .and_then(|rects| rects.action)
        .expect("the notice offers Undo");
    frames(&mut runtime, &ctx, size, start, click_at(undo.center()));
    assert_eq!(runtime.work().unsaved().next(), Some(&kept), "back again");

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
fn open_at_launch_can_open_the_workspace_every_time() {
    let (host, root) = temp_host("open-at-launch");
    let ctx = egui::Context::default();
    let start = Instant::now();
    let boot = || {
        Runtime::new(Engine::boot(&host).unwrap())
            .unwrap()
            .remembering(true)
    };
    let mut runtime = boot();
    frame_with(&mut runtime, &ctx, start, Vec::new());
    assert!(!sue_wm::opens_in_workspace(&runtime.engine.world.rice));
    // A project on the list: Sue opens on Sue START.
    let project = root.join("album.sue");
    runtime.request(
        ShellRequest::Create {
            applet: AppletId::new(sue_paint::ID).unwrap(),
            key: "Square Post".to_owned(),
        },
        &mut NoTextures,
        start,
    );
    runtime.save_project_to(&project).unwrap();
    runtime
        .engine
        .history
        .apply(
            &mut runtime.engine.world,
            sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
                sue_wm::OPEN_AT_LAUNCH_KEY,
                sue_rice::RiceValue::Text("workspace".to_owned()),
            )),
        )
        .unwrap();
    frame_with(&mut runtime, &ctx, start, Vec::new());
    runtime.shutdown();
    let rice = std::fs::read_to_string(runtime.engine.rice_path()).unwrap();
    assert!(rice.contains("open_at_launch = \"workspace\""), "{rice}");
    // Started again, Sue opens straight into the workspace, in place,
    // though Sue START has the project to show.
    let mut again = boot();
    frame_with(&mut again, &ctx, start, Vec::new());
    assert!(again.work().recent().next().is_some());
    assert_eq!(
        again.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert!(!again.shell.hub_open(), "no trip through Sue START");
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

/// Where Sue START's side bar drew `button`.
fn side(runtime: &Runtime, button: StartButton) -> egui::Rect {
    runtime
        .shell
        .start_buttons()
        .iter()
        .find(|(what, _)| *what == button)
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("{button:?} is in the side bar"))
}

/// The side bar's buttons, top to bottom.
fn side_buttons(runtime: &Runtime) -> Vec<StartButton> {
    let mut buttons = runtime.shell.start_buttons().to_vec();
    buttons.sort_by(|a, b| a.1.top().total_cmp(&b.1.top()));
    buttons.into_iter().map(|(what, _)| what).collect()
}

/// Where the control that holds keyboard focus was drawn.
fn focused_rect(ctx: &egui::Context) -> Option<egui::Rect> {
    let id = ctx.memory(|memory| memory.focused())?;
    ctx.read_response(id).map(|response| response.rect)
}

/// A runtime on Sue START at `size`, with `photo.png` on its list when
/// `recent`.
fn on_start(tag: &str, size: egui::Vec2, recent: bool) -> (Runtime, PathBuf, PathBuf) {
    let (mut runtime, root) = runtime(tag);
    let ctx = egui::Context::default();
    let start = Instant::now();
    std::fs::create_dir_all(&root).unwrap();
    let photo = root.join("photo.png");
    png(&photo);
    // Sue boots on its first frame, into the workspace with nothing
    // recent; Sue START comes after.
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    if recent {
        runtime.request(
            ShellRequest::Remember {
                path: photo.clone(),
                saved: true,
            },
            &mut NoTextures,
            start,
        );
    }
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(runtime.shell.hub_open());
    (runtime, root, photo)
}

#[test]
fn starts_side_bar_buttons_run_the_commands_sue_has() {
    let size = vec2(1440.0, 900.0);
    let (mut runtime, root, photo) = on_start("start-side", size, true);
    let ctx = egui::Context::default();
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    // Making something at the top, Sue's own at the bottom.
    assert_eq!(
        side_buttons(&runtime),
        [
            StartButton::New,
            StartButton::Open,
            StartButton::Palette,
            StartButton::Settings,
            StartButton::About
        ]
    );
    let page = runtime.shell.page_rect();
    for (_, rect) in runtime.shell.start_buttons() {
        assert!(rect.left() < page.left() + 220.0, "{rect:?} is at the left");
        assert!(rect.height() >= 28.0, "{rect:?} is large enough to hit");
    }
    let new = side(&runtime, StartButton::New);
    let about = side(&runtime, StartButton::About);
    assert!(about.top() - new.bottom() > 300.0, "two groups, apart");

    // Open asks the system's open dialog, as Ctrl+O does.
    let open = side(&runtime, StartButton::Open);
    frames(&mut runtime, &ctx, size, start, click_at(open.center()));
    assert!(
        runtime.answer_pick(&photo, &mut NoTextures, start),
        "Open asked for a file"
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert!(
        runtime.shell.start_buttons().is_empty(),
        "covered by the page"
    );

    // The command palette, Settings and About Sue open over Sue START.
    let back = |runtime: &mut Runtime| {
        runtime.shell.dismiss_overlays();
        runtime.shell.close_window();
        runtime.shell.close_about();
        runtime.request(ShellRequest::Hub, &mut NoTextures, start);
        frames(runtime, &ctx, size, start, |_| Vec::new());
        assert!(runtime.shell.hub_open());
    };
    back(&mut runtime);
    let palette = side(&runtime, StartButton::Palette);
    frames(&mut runtime, &ctx, size, start, click_at(palette.center()));
    assert!(runtime.shell.palette_open(), "the command palette");
    back(&mut runtime);
    let settings = side(&runtime, StartButton::Settings);
    frames(&mut runtime, &ctx, size, start, click_at(settings.center()));
    assert!(runtime.shell.window().is_some(), "Settings");
    back(&mut runtime);
    let about = side(&runtime, StartButton::About);
    frames(&mut runtime, &ctx, size, start, click_at(about.center()));
    assert!(runtime.shell.about_open(), "About Sue");
    back(&mut runtime);

    // New goes into the workspace and opens the New dialog there, as
    // Ctrl+N does.
    let new = side(&runtime, StartButton::New);
    frames(&mut runtime, &ctx, size, start, click_at(new.center()));
    let paint = AppletId::new(sue_paint::ID).unwrap();
    assert_eq!(runtime.shell.page(), Some(&paint));
    assert!(
        runtime.applets.get(&paint).unwrap().captures_keys(),
        "the New dialog is open"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_keyboard_reaches_the_side_bar() {
    let size = vec2(1440.0, 900.0);
    let ctx = egui::Context::default();
    let start = Instant::now();
    let press = |runtime: &mut Runtime, pressed: egui::Key| {
        frames(runtime, &ctx, size, start, |frame| {
            if frame == 0 {
                vec![key(pressed, egui::Modifiers::NONE)]
            } else {
                Vec::new()
            }
        });
    };
    // With nothing recent, focus starts on New; Down walks to Open, and
    // Space presses it.
    let (mut runtime, root, photo) = on_start("start-side-keys", size, false);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        focused_rect(&ctx),
        Some(side(&runtime, StartButton::New)),
        "focus starts on New"
    );
    press(&mut runtime, egui::Key::ArrowDown);
    assert_eq!(focused_rect(&ctx), Some(side(&runtime, StartButton::Open)));
    press(&mut runtime, egui::Key::Space);
    assert!(
        runtime.answer_pick(&photo, &mut NoTextures, start),
        "Space on Open asked for a file"
    );
    let _ = std::fs::remove_dir_all(&root);

    // With a card, focus starts on it; Left goes into the side bar,
    // Right back to the cards, and Enter there still opens the card.
    let ctx = egui::Context::default();
    let press = |runtime: &mut Runtime, pressed: egui::Key| {
        frames(runtime, &ctx, size, start, |frame| {
            if frame == 0 {
                vec![key(pressed, egui::Modifiers::NONE)]
            } else {
                Vec::new()
            }
        });
    };
    let (mut runtime, root, photo) = on_start("start-side-keys-cards", size, true);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let card = hub_row(&runtime, &HubRow::Open(photo.clone())).unwrap();
    assert_eq!(focused_rect(&ctx), Some(card), "focus starts on the card");
    press(&mut runtime, egui::Key::ArrowLeft);
    assert_eq!(focused_rect(&ctx), Some(side(&runtime, StartButton::New)));
    // Up from the first wraps to the last, About Sue.
    press(&mut runtime, egui::Key::ArrowUp);
    assert_eq!(focused_rect(&ctx), Some(side(&runtime, StartButton::About)));
    press(&mut runtime, egui::Key::ArrowRight);
    assert_eq!(focused_rect(&ctx), Some(card), "back on the card");
    press(&mut runtime, egui::Key::Enter);
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID),
        "Enter opened the card"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_narrow_start_folds_the_side_bar_to_its_icons() {
    // A narrow window on a computer: icons only, still every button.
    let size = vec2(520.0, 800.0);
    let ctx = egui::Context::default();
    let start = Instant::now();
    let (mut runtime, root, photo) = on_start("start-side-narrow", size, true);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(side_buttons(&runtime).len(), 5);
    for (what, rect) in runtime.shell.start_buttons() {
        assert!(
            (rect.width() - rect.height()).abs() < 0.5,
            "{what:?} is a square: {rect:?}"
        );
        assert!(rect.right() < 60.0, "{what:?} keeps to the edge: {rect:?}");
    }
    let card = hub_row(&runtime, &HubRow::Open(photo.clone())).unwrap();
    assert!(card.width() >= 232.0, "the card keeps its room: {card:?}");
    let open = side(&runtime, StartButton::Open);
    frames(&mut runtime, &ctx, size, start, click_at(open.center()));
    assert!(runtime.answer_pick(&photo, &mut NoTextures, start));
    let _ = std::fs::remove_dir_all(&root);

    // A phone: icons only, as large as a finger needs.
    let size = vec2(390.0, 844.0);
    let ctx = egui::Context::default();
    let (mut runtime, root, _) = on_start("start-side-phone", size, true);
    runtime
        .engine
        .history
        .apply(
            &mut runtime.engine.world,
            sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
                sue_wm::INTERFACE_KEY,
                sue_rice::RiceValue::Text("phone".to_owned()),
            )),
        )
        .unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        runtime.shell.form_factor(),
        sue_platform::FormFactor::Mobile
    );
    assert_eq!(side_buttons(&runtime).len(), 5);
    for (what, rect) in runtime.shell.start_buttons() {
        assert!(rect.height() >= 44.0, "{what:?} takes a finger: {rect:?}");
        assert!(rect.right() < 70.0, "{what:?} keeps to the edge: {rect:?}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// What a frame drew: its texts, and the rectangles it outlined with
/// their lines.
type Drawn = (Vec<(String, egui::Rect)>, Vec<(egui::Rect, egui::Stroke)>);

/// One frame at 1440 by 900, and what it drew.
fn look(
    runtime: &mut Runtime,
    ctx: &egui::Context,
    now: Instant,
    events: Vec<egui::Event>,
) -> Drawn {
    let output = ctx.run_ui(next_frame_input(ctx, events), |ui| {
        runtime.ui(ui, &mut NoTextures, now)
    });
    let texts = text_rects(&output);
    let mut outlines = Vec::new();
    for clipped in &output.shapes {
        let mut find = |shape: &egui::Shape| {
            if let egui::Shape::Rect(rect) = shape
                && rect.stroke.color.a() > 0
            {
                outlines.push((rect.rect, rect.stroke));
            }
        };
        match &clipped.shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(&mut find),
            shape => find(shape),
        }
    }
    output.drop_without_applying_deltas();
    (texts, outlines)
}

#[test]
fn every_side_bar_button_shows_a_focus_ring_and_a_tooltip() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let size = vec2(1440.0, 900.0);
    let (mut runtime, root, _) = on_start("start-side-tips", size, true);
    let ctx = egui::Context::default();
    let mut now = Instant::now();
    let focus = runtime.shell.theme().focus_stroke();
    for _ in 0..4 {
        look(&mut runtime, &ctx, now, Vec::new());
    }
    let buttons = runtime.shell.start_buttons().to_vec();
    assert_eq!(buttons.len(), 5);
    let hints = [
        (StartButton::New, "Make a new canvas"),
        (StartButton::Open, "Open a picture or a project from a file"),
        (StartButton::Palette, "Find any command by its name"),
        (StartButton::Settings, "Change how Sue looks and works"),
        (
            StartButton::About,
            "The version, the license and the source code",
        ),
    ];
    // The keyboard first, so egui shows focus rings.
    look(
        &mut runtime,
        &ctx,
        now,
        vec![key(egui::Key::ArrowLeft, egui::Modifiers::NONE)],
    );
    let mut faults = Vec::new();
    for (index, (what, hint)) in hints.iter().enumerate() {
        let rect = side(&runtime, *what);
        if index > 0 {
            look(
                &mut runtime,
                &ctx,
                now,
                vec![key(egui::Key::ArrowDown, egui::Modifiers::NONE)],
            );
        }
        let mut outlines = Vec::new();
        for _ in 0..6 {
            now += Duration::from_millis(16);
            outlines = look(&mut runtime, &ctx, now, Vec::new()).1;
        }
        if focused_rect(&ctx) != Some(rect) {
            faults.push(format!("{what:?} is not reached by the arrow keys"));
        }
        let ring = outlines
            .iter()
            .any(|(drawn, stroke)| *stroke == focus && rect.expand(4.0).contains_rect(*drawn));
        if !ring {
            faults.push(format!("{what:?} shows no focus ring"));
        }
        // The pointer rests on it: its tooltip says its help line.
        look(
            &mut runtime,
            &ctx,
            now,
            vec![egui::Event::PointerMoved(rect.center())],
        );
        let mut texts = Vec::new();
        for _ in 0..70 {
            now += Duration::from_millis(16);
            texts = look(&mut runtime, &ctx, now, Vec::new()).0;
        }
        if !texts.iter().any(|(text, _)| text == hint) {
            faults.push(format!("{what:?} shows no tooltip saying {hint:?}"));
        }
        look(
            &mut runtime,
            &ctx,
            now,
            vec![egui::Event::PointerMoved(Pos2::new(900.0, 880.0))],
        );
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    let _ = std::fs::remove_dir_all(&root);
}
