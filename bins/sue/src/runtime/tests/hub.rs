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
fn sue_starts_on_the_launcher_with_or_without_recent_projects() {
    let (host, root) = temp_host("start-boot");
    let ctx = egui::Context::default();
    let size = vec2(1440.0, 900.0);
    let start = Instant::now();
    let boot = || {
        Runtime::new(Engine::boot(&host).unwrap())
            .unwrap()
            .remembering(true)
    };
    // The first start offers Draw directly, even with no recent files.
    let mut runtime = boot();
    frame_with(&mut runtime, &ctx, start, Vec::new());
    assert!(runtime.shell.hub_open());
    assert_eq!(runtime.shell.page(), None);
    let draw = side(&runtime, StartButton::Draw);
    frames(&mut runtime, &ctx, size, start, click_at(draw.center()));
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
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
        .filter(|row| matches!(row, HubRow::Open(_) | HubRow::Recover(_)))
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
    // Observe the Undo button just after the entrance animation. Waiting
    // for background previews to finish can otherwise advance the test
    // clock beyond the entire ten-second undo interval on a busy host.
    let click_and_show_undo = |runtime: &mut Runtime, center| {
        let mut click = click_at(center);
        for frame in 0..24 {
            let raw = next_frame_input(&ctx, click(frame));
            let now = start + Duration::from_millis(16 * frame as u64);
            ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now))
                .drop_without_applying_deltas();
        }
    };
    let listed = order(&runtime);
    let remove = hub_row(&runtime, &HubRow::Remove(album.clone())).unwrap();
    click_and_show_undo(&mut runtime, remove.center());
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
    click_and_show_undo(&mut runtime, discard.center());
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
        let mut output = ctx.run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, start));
        // A thumbnail may still arrive on a busy computer.
        output.textures_delta.clear();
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
    // Sue boots on its first frame. Add the fixture after that.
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
            StartButton::Draw,
            StartButton::New,
            StartButton::Open,
            StartButton::Recovery,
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
    // With nothing recent, focus starts on Draw. Down walks to Open, and
    // Space presses it.
    let (mut runtime, root, photo) = on_start("start-side-keys", size, false);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert_eq!(
        focused_rect(&ctx),
        Some(side(&runtime, StartButton::Draw)),
        "focus starts on Draw"
    );
    press(&mut runtime, egui::Key::ArrowDown);
    assert_eq!(focused_rect(&ctx), Some(side(&runtime, StartButton::New)));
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
    assert_eq!(focused_rect(&ctx), Some(side(&runtime, StartButton::Draw)));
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
    assert_eq!(side_buttons(&runtime).len(), 7);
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

    // The same commands move into the launcher's bottom navigation and pages on a phone.
    let size = vec2(390.0, 844.0);
    let ctx = egui::Context::default();
    let (mut runtime, root, phone_photo) = on_start("start-side-phone", size, true);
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
    let draw = side(&runtime, StartButton::Draw);
    let open = side(&runtime, StartButton::Open);
    assert!(draw.width() >= 52. && draw.height() >= 52.);
    assert!(draw.center().y > size.y - 50.);
    assert!((draw.center().x - size.x / 2.).abs() < 1.);
    assert!(open.left() > draw.right() && (open.top() - draw.top()).abs() < 1.);
    frames(&mut runtime, &ctx, size, start, click_at(open.center()));
    assert!(runtime.answer_pick(&phone_photo, &mut NoTextures, start));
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
    assert_eq!(buttons.len(), 7);
    let hints = [
        (StartButton::Draw, "Open Sue Paint or return to your canvas"),
        (StartButton::New, "Make a new canvas"),
        (StartButton::Open, "Open a picture or a project from a file"),
        (StartButton::Recovery, "Open a copy of an earlier save"),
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

#[test]
fn draw_resumes_the_exact_current_canvas_and_presets_open_blank_layers() {
    let ctx = egui::Context::default();
    let size = vec2(1366., 768.);
    let start = Instant::now();
    let (mut runtime, root, _) = on_start("start-blank", size, false);
    let paint = AppletId::new(sue_paint::ID).unwrap();
    let focus = |rt: &Runtime| rt.applets.get(&paint).and_then(|a| a.focus()).unwrap();
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    let choose = |rt: &mut Runtime, key: &str| {
        let rect = rt
            .shell
            .start_templates()
            .iter()
            .find(|(id, _)| id == key)
            .unwrap()
            .1;
        frames(rt, &ctx, size, start, click_at(rect.center()));
        assert_eq!(rt.shell.page(), Some(&paint));
    };
    let blank_presets = |rt: &Runtime| {
        let choices = rt.shell.start_templates();
        assert_eq!(choices.len(), 13);
        assert!(choices.iter().all(|(key, _)| !key.starts_with("sample.")));
    };
    blank_presets(&runtime);
    choose(&mut runtime, "Illustration");
    let first = focus(&runtime);
    let before = sue_paint::doc::layers(&runtime.engine.world.arena, first)
        .iter()
        .map(|l| l.id)
        .collect::<Vec<_>>();
    assert!(!before.is_empty());
    assert!(runtime.project().is_none());
    let to_start = |rt: &mut Runtime| {
        rt.request(ShellRequest::Hub, &mut NoTextures, start);
        frames(rt, &ctx, size, start, |_| Vec::new());
        blank_presets(rt);
    };
    to_start(&mut runtime);
    let draw = side(&runtime, StartButton::Draw);
    frames(&mut runtime, &ctx, size, start, click_at(draw.center()));
    assert_eq!(focus(&runtime), first);
    assert_eq!(runtime.shell.page(), Some(&paint));
    to_start(&mut runtime);
    choose(&mut runtime, "Transparent Sprite");
    let second = focus(&runtime);
    assert_ne!(first, second);
    let arena = &runtime.engine.world.arena;
    let layers = sue_paint::doc::layers(arena, second);
    assert_eq!(layers.len(), 1);
    let tile = sue_paint::doc::raster(arena, layers[0].id).unwrap();
    assert_eq!((tile.width(), tile.height()), (512, 512));
    assert!(before.iter().all(|id| arena.get_by_id(*id).is_ok()));
    let still = focus(&runtime);
    to_start(&mut runtime);
    choose(&mut runtime, "animation");
    assert_eq!(focus(&runtime), still, "settings come before creation");
    frames(&mut runtime, &ctx, size, start, |i| {
        if i == 1 {
            vec![key(egui::Key::Enter, egui::Modifiers::NONE)]
        } else {
            Vec::new()
        }
    });
    assert_ne!(focus(&runtime), still);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn touch_draw_starts_one_blank_illustration_and_resumes_it_across_visits() {
    for (form, size) in [("phone", vec2(390., 844.)), ("tablet", vec2(768., 1024.))] {
        let ctx = egui::Context::default();
        let start = Instant::now();
        let (mut runtime, root, _) = on_start(&format!("quick-draw-{form}"), size, false);
        runtime
            .engine
            .history
            .apply(
                &mut runtime.engine.world,
                sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
                    sue_wm::INTERFACE_KEY,
                    sue_rice::RiceValue::Text(form.to_owned()),
                )),
            )
            .unwrap();
        frames(&mut runtime, &ctx, size, start, |_| Vec::new());
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let mut first = None;
        for _ in 0..2 {
            let at = side(&runtime, StartButton::Draw).center();
            frames(&mut runtime, &ctx, size, start, click_at(at));
            assert_eq!(runtime.shell.page(), Some(&paint));
            let picture = runtime.applets.get(&paint).unwrap().focus().unwrap();
            assert_eq!(
                *first.get_or_insert(picture),
                picture,
                "Draw must preserve the open canvas"
            );
            let arena = &runtime.engine.world.arena;
            assert_eq!(
                sue_model::picture::size(arena.get_by_id(picture).unwrap()),
                Some([1600, 1200])
            );
            assert_eq!(
                arena
                    .iter()
                    .filter(|(_, entity)| sue_model::picture::size(entity).is_some())
                    .count(),
                1
            );
            runtime.request(ShellRequest::Hub, &mut NoTextures, start);
            frames(&mut runtime, &ctx, size, start, |_| Vec::new());
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn world_space_start_opens_a_camera_plane_and_tracks_in_one_click() {
    use sue_paint::{anim, three::world};

    for (form, size) in [
        ("desktop", vec2(1366., 768.)),
        ("phone", vec2(390., 844.)),
        ("tablet", vec2(768., 1024.)),
    ] {
        let ctx = egui::Context::default();
        let start = Instant::now();
        let (mut runtime, root, _) = on_start(&format!("world-start-{form}"), size, false);
        runtime
            .engine
            .history
            .apply(
                &mut runtime.engine.world,
                sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
                    sue_wm::INTERFACE_KEY,
                    sue_rice::RiceValue::Text(form.to_owned()),
                )),
            )
            .unwrap();
        frames(&mut runtime, &ctx, size, start, |_| Vec::new());
        let world_button = runtime
            .shell
            .start_templates()
            .iter()
            .find(|(key, _)| key == "world")
            .unwrap()
            .1;
        assert!(
            runtime.shell.page_rect().contains_rect(world_button),
            "{form}: {world_button:?}"
        );
        frames(
            &mut runtime,
            &ctx,
            size,
            start,
            click_at(world_button.center()),
        );
        let paint = AppletId::new(sue_paint::ID).unwrap();
        assert_eq!(runtime.shell.page(), Some(&paint), "{form}");
        let picture = runtime.applets.get(&paint).unwrap().focus().unwrap();
        let arena = &runtime.engine.world.arena;
        assert_eq!(
            sue_model::picture::size(arena.get_by_id(picture).unwrap()),
            Some([1280, 720])
        );
        let camera = sue_model::picture::layers(arena, picture)
            .into_iter()
            .find(|&id| world::is_world(arena, id))
            .expect("an editable World Space camera");
        let planes = world::members(arena, picture, camera);
        assert_eq!(planes.len(), 1);
        assert!(sue_paint::doc::raster(arena, planes[0]).is_some());
        let timeline = anim::timeline(arena, picture).unwrap();
        assert_eq!(timeline.rate, sue_core::Rate::new(24, 1));
        assert_eq!(anim::length(arena, picture), 96);
        for layer in [camera, planes[0]] {
            assert!(anim::setup::track_of_layer(timeline, layer).is_some());
        }
        assert!(runtime.project().is_none());
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn start_search_filters_by_folder_and_enter_opens_the_right_picture() {
    let ctx = egui::Context::default();
    let size = vec2(1440., 900.);
    let start = Instant::now();
    let (mut runtime, root, first) = on_start("start-find", size, true);
    let folder = root.join("Aurora");
    std::fs::create_dir_all(&folder).unwrap();
    let next = folder.join("photo.png");
    png(&next);
    runtime.request(
        ShellRequest::Remember {
            path: next.clone(),
            saved: true,
        },
        &mut NoTextures,
        start,
    );
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::F,
        egui::Modifiers::COMMAND,
    );
    frames(&mut runtime, &ctx, size, start, |f| {
        if f == 0 {
            vec![egui::Event::Text("aurora".into())]
        } else {
            vec![]
        }
    });
    assert!(hub_row(&runtime, &HubRow::Open(first.clone())).is_none());
    assert!(hub_row(&runtime, &HubRow::Open(next)).is_some());
    press(
        &mut runtime,
        &ctx,
        start,
        egui::Key::Enter,
        egui::Modifiers::NONE,
    );
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| Vec::new());
    assert!(
        hub_row(&runtime, &HubRow::Open(first)).is_some(),
        "returning clears the filter"
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn start_buttons_do_not_overlap_the_templates_at_phone_or_tablet_width() {
    let size = vec2(390., 844.);
    let (mut runtime, root, _) = on_start("start-touch", size, false);
    let ctx = egui::Context::default();
    let start = Instant::now();
    for (form, size) in [
        ("phone", vec2(320., 568.)),
        ("phone", vec2(390., 844.)),
        ("phone", vec2(712., 320.)),
        ("tablet", vec2(768., 1024.)),
        ("tablet", vec2(1180., 820.)),
    ] {
        runtime
            .engine
            .history
            .apply(
                &mut runtime.engine.world,
                sue_wm::RiceEdit(sue_rice::SetRiceValue::new(
                    sue_wm::INTERFACE_KEY,
                    sue_rice::RiceValue::Text(form.to_owned()),
                )),
            )
            .unwrap();
        frames(&mut runtime, &ctx, size, start, |_| vec![]);
        let draw = side(&runtime, StartButton::Draw);
        assert!(
            runtime.shell.page_rect().contains_rect(draw),
            "{form} {size:?} {draw:?}"
        );
        let buttons = runtime.shell.start_buttons();
        for (i, (_, rect)) in buttons.iter().enumerate() {
            assert!(rect.height() >= 44.);
            assert!(
                buttons[i + 1..]
                    .iter()
                    .all(|(_, other)| !other.intersects(*rect))
            );
        }
        let choices = runtime.shell.start_templates();
        assert_eq!(choices.len(), 13);
        assert!(choices.iter().any(|(id, _)| id == "animation"));
        assert!(choices.iter().any(|(id, _)| id == "world"));
        for (i, (_, rect)) in choices.iter().enumerate() {
            assert!(
                rect.height() >= 44. && rect.right() <= size.x,
                "{form}: {rect:?}"
            );
            assert!(
                choices[i + 1..]
                    .iter()
                    .all(|(_, other)| !other.intersects(*rect))
            );
            // Offscreen content can share coordinates with the fixed bar.
            // Only the scrolling page portion accepts a gesture.
            let mut visible = runtime.shell.page_rect();
            visible.max.y = draw.top() - 1.;
            let shown = visible.intersect(*rect);
            if shown.is_positive() {
                assert!(
                    buttons
                        .iter()
                        .filter(|(id, _)| *id != StartButton::Settings)
                        .all(|(_, other)| !other.intersects(shown))
                );
            }
        }
    }
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn start_list_opens_files_and_keeps_remove_separate() {
    let size = vec2(1440., 900.);
    let (mut runtime, root, path) = on_start("start-list", size, true);
    let ctx = egui::Context::default();
    let start = Instant::now();
    frames(&mut runtime, &ctx, size, start, |_| vec![]);
    let mode = runtime.shell.start_view_button().unwrap();
    let photo = HubRow::Open(path.clone());
    let card = hub_row(&runtime, &photo).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(mode.center()));
    let row = hub_row(&runtime, &photo).unwrap();
    let remove = hub_row(&runtime, &HubRow::Remove(path.clone())).unwrap();
    assert!(row.height() < card.height() * 0.5);
    assert!(row.width() > card.width());
    assert!(remove.width() >= 44. && !row.contains(remove.center()));
    frames(&mut runtime, &ctx, size, start, click_at(row.center()));
    assert_eq!(
        runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    runtime.request(ShellRequest::Hub, &mut NoTextures, start);
    frames(&mut runtime, &ctx, size, start, |_| vec![]);
    let remove = hub_row(&runtime, &HubRow::Remove(path.clone())).unwrap();
    frames(&mut runtime, &ctx, size, start, click_at(remove.center()));
    assert!(hub_row(&runtime, &photo).is_none());
    assert!(path.exists());
    assert!(runtime.shell.hub_open());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn start_favorites_and_labels_survive_a_new_view_and_dont_open_a_project() {
    use sue_wm::LabelEdit;
    let size = vec2(1440., 900.);
    let (mut rt, root, path) = on_start("start-library", size, true);
    let start = Instant::now();
    let ctx = egui::Context::default();
    let draw = |rt: &mut Runtime| frames(rt, &ctx, size, start, |_| vec![]);
    let click =
        |rt: &mut Runtime, at: egui::Rect| frames(rt, &ctx, size, start, click_at(at.center()));
    let button = |rt: &Runtime, key: &str| {
        rt.shell
            .start_library_control(key)
            .unwrap_or_else(|| panic!("missing {key}"))
    };
    let row = |rt: &Runtime, what: HubRow| {
        hub_row(rt, &what).unwrap_or_else(|| panic!("missing {what:?}"))
    };
    let saved = std::fs::read(&path).unwrap();
    draw(&mut rt);
    let mode = rt.shell.start_view_button().unwrap();
    click(&mut rt, mode);
    let star = row(&rt, HubRow::Star(path.clone()));
    assert!(star.width() >= 44.);
    assert!(!row(&rt, HubRow::Open(path.clone())).contains(star.center()));
    assert!(!row(&rt, HubRow::Remove(path.clone())).contains(star.center()));
    click(&mut rt, star);
    assert!(rt.work().is_favorite(&path));
    let label = button(&rt, "labels");
    click(&mut rt, label);
    let open = |rt: &mut Runtime| {
        let tag = row(rt, HubRow::Labels(path.clone()));
        click(rt, tag);
        let input = button(rt, "input");
        click(rt, input);
        frames(rt, &ctx, size, start, |f| {
            if f == 0 {
                vec![egui::Event::Text("Night studies".to_owned())]
            } else {
                vec![]
            }
        });
    };
    open(&mut rt);
    press(
        &mut rt,
        &ctx,
        start,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    if rt.shell.start_library_control("save").is_some() {
        press(
            &mut rt,
            &ctx,
            start,
            egui::Key::Escape,
            egui::Modifiers::NONE,
        );
    }
    assert!(!rt.work().has_label(&path, "Night studies"));
    open(&mut rt);
    let save = button(&rt, "save");
    click(&mut rt, save);
    draw(&mut rt);
    assert!(rt.work().has_label(&path, "Night studies"));
    let other = root.join("New.png");
    png(&other);
    rt.request(
        ShellRequest::Remember {
            path: other.clone(),
            saved: true,
        },
        &mut NoTextures,
        start,
    );
    draw(&mut rt);
    let search = rt.shell.start_search().unwrap();
    click(&mut rt, search);
    frames(&mut rt, &ctx, size, start, |f| {
        if f == 0 {
            vec![egui::Event::Text("nigHt".to_owned())]
        } else {
            vec![]
        }
    });
    assert!(hub_row(&rt, &HubRow::Open(path.clone())).is_some());
    assert!(hub_row(&rt, &HubRow::Open(other.clone())).is_none());
    press(
        &mut rt,
        &ctx,
        start,
        egui::Key::Escape,
        egui::Modifiers::NONE,
    );
    draw(&mut rt);
    rt.request(ShellRequest::Forget(path.clone()), &mut NoTextures, start);
    draw(&mut rt);
    assert!(hub_row(&rt, &HubRow::Open(path.clone())).is_none());
    let starred = button(&rt, "favorites");
    click(&mut rt, starred);
    assert!(hub_row(&rt, &HubRow::Open(path.clone())).is_some());
    assert!(hub_row(&rt, &HubRow::Open(other.clone())).is_none());
    let off = row(&rt, HubRow::Star(path.clone()));
    click(&mut rt, off);
    draw(&mut rt);
    assert!(!rt.work().is_favorite(&path));
    assert!(rt.work().has_label(&path, "Night studies"));
    assert!(rt.shell.hub_open());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    rt.request(
        ShellRequest::Labels(LabelEdit::ForFile {
            path: path.clone(),
            names: vec!["".into(), "Plants".into(), "  Plants ".into()],
        }),
        &mut NoTextures,
        start,
    );
    assert!(rt.work().has_label(&path, "Plants"));
    assert!(!rt.work().has_label(&path, "Night studies"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn start_more_projects_goes_beyond_the_first_twelve_on_a_phone() {
    let size = vec2(390., 844.);
    let (mut rt, root, path) = on_start("start-page", size, true);
    let ctx = egui::Context::default();
    let start = Instant::now();
    for i in 0..16 {
        let next = root.join(format!("Image-{i}.png"));
        png(&next);
        rt.request(
            ShellRequest::Remember {
                path: next,
                saved: true,
            },
            &mut NoTextures,
            start,
        );
    }
    frames(&mut rt, &ctx, size, start, |_| vec![]);
    let count = |rt: &Runtime| {
        rt.shell
            .hub_rows()
            .iter()
            .filter(|(key, _)| matches!(key, HubRow::Open(_)))
            .count()
    };
    assert_eq!(count(&rt), 12);
    assert!(hub_row(&rt, &HubRow::Open(path)).is_none());
    let more = rt.shell.start_library_control("more").unwrap();
    assert!(more.width() >= 44.);
    assert!(more.height() >= 44.);
    for key in ["favorites", "labels"] {
        let area = rt.shell.start_library_control(key).unwrap();
        assert!(area.width() >= 36. && area.right() <= size.x);
        assert!(!area.intersects(rt.shell.start_search().unwrap()));
    }
    let _ = std::fs::remove_dir_all(root);
}
