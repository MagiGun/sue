//! Tests of the shell.

use std::sync::{Arc, Mutex};

use sue_core::Arena;
use sue_platform::NoTextures;

use super::*;
use crate::{AppletManifest, Launchpad, SueApplet};

/// A studio that notes the widget fill its page and its menus are drawn
/// with.
struct Probe(Arc<Mutex<Vec<egui::Color32>>>);

impl SueApplet for Probe {
    fn manifest(&self) -> AppletManifest {
        AppletManifest::new(
            "probe",
            "Probe",
            AppletRole::Studio,
            crate::icons::Icon::AppGeneric,
        )
    }

    fn page_ui(&mut self, ui: &mut Ui, _cx: &mut AppletContext<'_>) {
        self.0
            .lock()
            .unwrap()
            .push(ui.visuals().widgets.inactive.bg_fill);
    }

    fn bar_ui(&mut self, ui: &mut Ui, _cx: &mut AppletContext<'_>) {
        self.0
            .lock()
            .unwrap()
            .push(ui.visuals().widgets.inactive.bg_fill);
    }
}

#[test]
fn a_page_and_its_menus_wear_sues_theme() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut launchpad = Launchpad::new();
    let probe = Arc::clone(&seen);
    launchpad
        .register(move || Box::new(Probe(Arc::clone(&probe))))
        .unwrap();
    let mut rice = RiceSchema::new();
    crate::register_rice(&mut rice).unwrap();
    rice.register_all(&launchpad.rice_declarations()).unwrap();
    let mut world = World {
        arena: Arena::new(),
        rice,
    };
    let mut history = UndoStack::new();
    let mut typing = Typing::default();
    let mut applets = launchpad.instantiate();
    let catalog = Catalog::default();
    let mut transport = Transport::default();
    let mut requests = Vec::new();
    let work = WorkList::default();
    let mut transfers = crate::Transfers::default();
    let theme = Theme::from_rice(&world.rice);
    let mut shell = Shell::new(
        WmConfig::from_rice(&world.rice).unwrap(),
        theme.clone(),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    shell.open(AppletId::new("probe").unwrap(), &applets);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        let mut io = ShellIo {
            world: &mut world,
            history: &mut history,
            sue_history: None,
            typing: &mut typing,
            applets: &mut applets,
            catalog: &catalog,
            textures: &mut NoTextures,
            audio: None,
            transport: &mut transport,
            requests: &mut requests,
            work: &work,
            project: None,
            transfers: &mut transfers,
        };
        ctx.run_ui(egui::RawInput::default(), |ui| {
            shell.ui(ui, &mut io, Instant::now());
        })
        .drop_without_applying_deltas();
    }
    // There is one theme: the page and its menus wear Sue's, as the
    // Hub, the status bar and windows do.
    let seen = seen.lock().unwrap();
    assert!(seen.len() >= 4, "{seen:?}");
    assert!(seen.iter().all(|fill| *fill == theme.pill), "{seen:?}");
    assert_eq!(
        ctx.global_style().visuals.widgets.inactive.bg_fill,
        theme.pill
    );
}

/// A studio that notes the layout it is handed and the room it has.
struct Layouts(Arc<Mutex<Vec<(FormFactor, f32)>>>);

impl SueApplet for Layouts {
    fn manifest(&self) -> AppletManifest {
        AppletManifest::new(
            "layouts",
            "Layouts",
            AppletRole::Studio,
            crate::icons::Icon::AppGeneric,
        )
    }

    fn page_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        self.0
            .lock()
            .unwrap()
            .push((cx.view.form_factor, ui.max_rect().width()));
    }
}

/// Everything a shell draws with, for a few frames at a time.
struct Rig {
    world: World,
    history: UndoStack<World>,
    typing: Typing,
    applets: Applets,
    catalog: Catalog,
    transport: Transport,
    requests: Vec<ShellRequest>,
    work: WorkList,
    transfers: crate::Transfers,
    ctx: egui::Context,
}

impl Rig {
    fn new(launchpad: &Launchpad) -> Self {
        let mut rice = RiceSchema::new();
        crate::register_rice(&mut rice).unwrap();
        rice.register_all(&launchpad.rice_declarations()).unwrap();
        Self {
            world: World {
                arena: Arena::new(),
                rice,
            },
            history: UndoStack::new(),
            typing: Typing::default(),
            applets: launchpad.instantiate(),
            catalog: Catalog::default(),
            transport: Transport::default(),
            requests: Vec::new(),
            work: WorkList::default(),
            transfers: crate::Transfers::default(),
            ctx: egui::Context::default(),
        }
    }

    fn with<R>(&mut self, work: impl FnOnce(&mut ShellIo<'_>) -> R) -> R {
        let mut io = ShellIo {
            world: &mut self.world,
            history: &mut self.history,
            sue_history: None,
            typing: &mut self.typing,
            applets: &mut self.applets,
            catalog: &self.catalog,
            textures: &mut NoTextures,
            audio: None,
            transport: &mut self.transport,
            requests: &mut self.requests,
            work: &self.work,
            project: None,
            transfers: &mut self.transfers,
        };
        work(&mut io)
    }

    fn frames(&mut self, shell: &mut Shell) {
        let ctx = self.ctx.clone();
        for _ in 0..3 {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1440.0, 900.0))),
                ..egui::RawInput::default()
            };
            self.with(|io| {
                ctx.run_ui(raw, |ui| shell.ui(ui, io, Instant::now()))
                    .drop_without_applying_deltas();
            });
        }
    }

    fn pick(&mut self, shell: &mut Shell, path: &[&str]) {
        self.with(|io| {
            shell.open_sue_menu(io);
            assert!(shell.sue_menu_pick(path, io, Instant::now()), "{path:?}");
        });
        self.frames(shell);
    }
}

/// Sets `display.interface` to `value` as Settings does, and draws.
fn set_interface(rig: &mut Rig, shell: &mut Shell, value: &str) {
    rig.world
        .rice
        .set(INTERFACE_KEY, sue_rice::RiceValue::Text(value.to_owned()))
        .unwrap();
    shell.apply_config(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
    );
    rig.frames(shell);
}

/// Draws a frame in a window of `size` on a screen of 2560 x 1440 points
/// and returns the sizes the shell asks the window to take.
fn asked_of_window(
    rig: &mut Rig,
    shell: &mut Shell,
    size: egui::Vec2,
    maximized: bool,
) -> Vec<egui::ViewportCommand> {
    use egui::ViewportCommand::{InnerSize, Maximized};
    let ctx = rig.ctx.clone();
    let window = Rect::from_min_size(egui::Pos2::ZERO, size);
    let mut raw = egui::RawInput {
        screen_rect: Some(window),
        ..egui::RawInput::default()
    };
    let info = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
    info.monitor_size = Some(vec2(2560.0, 1440.0));
    info.inner_rect = Some(window);
    info.maximized = Some(maximized);
    rig.with(|io| {
        let output = ctx.run_ui(raw, |ui| shell.ui(ui, io, Instant::now()));
        let root = output.viewport_output.get(&egui::ViewportId::ROOT);
        let mut asked = root.map(|root| root.commands.clone()).unwrap_or_default();
        output.drop_without_applying_deltas();
        asked.retain(|one| matches!(one, InnerSize(_) | Maximized(_)));
        asked
    })
}

#[test]
fn the_phone_layout_gives_a_computers_window_a_phones_shape() {
    use egui::ViewportCommand::{InnerSize, Maximized};
    let launchpad = Launchpad::new();
    let mut rig = Rig::new(&launchpad);
    let mut shell = Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    let (wide, upright) = (vec2(1440.0, 900.0), vec2(709.0, 1260.0));
    assert!(asked_of_window(&mut rig, &mut shell, wide, false).is_empty());
    for maximized in [false, true] {
        set_interface(&mut rig, &mut shell, "phone");
        let asked = asked_of_window(&mut rig, &mut shell, wide, maximized);
        assert_eq!(asked.contains(&Maximized(false)), maximized, "{asked:?}");
        assert_eq!(asked.last(), Some(&InnerSize(upright)), "{asked:?}");
        // Once: a size given to it by hand afterwards stays.
        let by_hand = vec2(500.0, 900.0);
        assert!(asked_of_window(&mut rig, &mut shell, by_hand, false).is_empty());
        set_interface(&mut rig, &mut shell, "auto");
        // `set_interface` draws: what it asked for came with its frames.
        assert!(asked_of_window(&mut rig, &mut shell, wide, maximized).is_empty());
    }
    // A phone's own window is the whole screen: nothing to shape.
    let mut phone = Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Mobile,
    );
    let asked = asked_of_window(&mut rig, &mut phone, vec2(412.0, 915.0), false);
    assert!(asked.is_empty(), "{asked:?}");
}

#[test]
fn leaving_the_phone_layout_gives_the_window_its_size_back() {
    use egui::ViewportCommand::{InnerSize, Maximized};
    let launchpad = Launchpad::new();
    let mut rig = Rig::new(&launchpad);
    let mut shell = Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    let wide = vec2(1440.0, 900.0);
    for maximized in [false, true] {
        set_interface(&mut rig, &mut shell, "phone");
        asked_of_window(&mut rig, &mut shell, wide, maximized);
        shell.config.interface = "auto".to_owned();
        let asked = asked_of_window(&mut rig, &mut shell, vec2(709.0, 1260.0), false);
        assert!(asked.contains(&InnerSize(wide)), "{asked:?}");
        assert_eq!(asked.contains(&Maximized(true)), maximized, "{asked:?}");
    }
}

#[test]
fn the_interface_setting_changes_what_every_studio_draws() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut launchpad = Launchpad::new();
    let probe = Arc::clone(&seen);
    launchpad
        .register(move || Box::new(Layouts(Arc::clone(&probe))))
        .unwrap();
    let mut rig = Rig::new(&launchpad);
    let mut shell = Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    shell.open(AppletId::new("layouts").unwrap(), &rig.applets);
    let last = |seen: &Arc<Mutex<Vec<(FormFactor, f32)>>>| *seen.lock().unwrap().last().unwrap();
    rig.frames(&mut shell);
    assert_eq!(last(&seen), (FormFactor::Desktop, 1440.0));

    // The Sue menu leaves the interface to Settings.
    rig.with(|io| shell.open_sue_menu(io));
    assert!(shell.sue_menu_labels(&["Interface"]).is_empty());
    shell.dismiss_overlays();

    assert_eq!(rig.ctx.global_style().spacing.item_spacing, vec2(4.0, 2.0));
    set_interface(&mut rig, &mut shell, "phone");
    assert_eq!(rig.ctx.global_style().spacing.item_spacing, vec2(8.0, 4.0));
    assert_eq!(
        rig.ctx.global_style().spacing.button_padding,
        vec2(12.0, 4.0)
    );
    assert_eq!(shell.form_factor(), FormFactor::Mobile);
    assert_eq!(shell.device_form_factor(), FormFactor::Desktop);
    assert_eq!(last(&seen), (FormFactor::Mobile, 1440.0));
    set_interface(&mut rig, &mut shell, "tablet");
    assert_eq!(last(&seen), (FormFactor::Tablet, 1440.0));
    set_interface(&mut rig, &mut shell, "auto");
    assert_eq!(last(&seen), (FormFactor::Desktop, 1440.0));
    assert_eq!(rig.ctx.global_style().spacing.item_spacing, vec2(4.0, 2.0));

    // A phone leaves Sue like any other app: no Quit there, while a
    // computer keeps it.
    let mut phone = Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Mobile,
    );
    phone.open(AppletId::new("layouts").unwrap(), &rig.applets);
    rig.with(|io| phone.open_sue_menu(io));
    assert!(!phone.sue_menu_labels(&[]).iter().any(|l| l == "Quit Sue"));
    rig.with(|io| shell.open_sue_menu(io));
    assert!(shell.sue_menu_labels(&[]).iter().any(|l| l == "Quit Sue"));
}

fn start_shell(rig: &Rig) -> Shell {
    Shell::new(
        WmConfig::from_rice(&rig.world.rice).unwrap(),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    )
}

#[test]
fn shell_error_serial_detects_duplicate_errors_independently_of_toasts() {
    let mut shell = start_shell(&Rig::new(&layouts_pad()));
    assert_eq!(shell.last_error(), (0, ""));
    shell.notify("Bad format", true);
    shell.notify("Bad format", true);
    assert_eq!(shell.last_error(), (2, "Bad format"));
    shell.notify("Loaded", false);
    assert_eq!(shell.last_error(), (2, "Bad format"));
    shell.notify_with(
        "Could not save",
        "Open",
        ShellRequest::OpenFile("test.sue".into()),
    );
    assert_eq!(shell.last_error(), (3, "Could not save"));
}

fn layouts_pad() -> Launchpad {
    let mut launchpad = Launchpad::new();
    launchpad
        .register(|| Box::new(Layouts(Arc::new(Mutex::new(Vec::new())))))
        .unwrap();
    launchpad
}

#[test]
fn sue_start_has_only_five_items_in_the_sue_menu_and_the_workspace_more() {
    let launchpad = layouts_pad();
    let mut rig = Rig::new(&launchpad);
    let mut shell = start_shell(&rig);
    rig.with(|io| shell.open_sue_menu(io));
    assert_eq!(
        shell.sue_menu_labels(&[]),
        [
            "Command Palette",
            "Check for Updates",
            "Settings",
            "About Sue",
            "Quit Sue"
        ]
    );
    // In the workspace the menu leads back to Sue START; it lists no
    // studios, no New and no interface of its own.
    shell.open(AppletId::new("layouts").unwrap(), &rig.applets);
    rig.with(|io| shell.open_sue_menu(io));
    let labels = shell.sue_menu_labels(&[]);
    assert_eq!(labels.first().map(String::as_str), Some("Sue START"));
    for gone in ["Studios", "Tools", "New", "Interface"] {
        assert!(!labels.iter().any(|label| label == gone), "{labels:?}");
    }
    assert!(labels.ends_with(&[
        "Command Palette".to_owned(),
        "Check for Updates".to_owned(),
        "Settings".to_owned(),
        "About Sue".to_owned(),
        "Quit Sue".to_owned()
    ]));
    rig.pick(&mut shell, &["Sue START"]);
    assert!(shell.hub_open());
}

#[test]
fn sue_start_offers_draw_and_keeps_recent_projects_in_order() {
    let launchpad = layouts_pad();
    // The launcher is useful even with no recent projects.
    let mut rig = Rig::new(&launchpad);
    let mut shell = start_shell(&rig);
    rig.with(|io| shell.boot(io));
    assert!(shell.hub_open());
    rig.frames(&mut shell);
    assert!(
        shell
            .start_buttons()
            .iter()
            .any(|(what, _)| *what == StartButton::Draw)
    );

    // Something recent: Sue START, which lists it.
    let mut rig = Rig::new(&launchpad);
    let root = std::env::temp_dir().join(format!("sue-start-{}", std::process::id()));
    sue_platform::fs::create_dir_all(&root).unwrap();
    let here = root.join("here.png");
    sue_platform::fs::write(&here, b"not a picture").unwrap();
    let gone = root.join("gone.png");
    rig.work.remember(&gone, false, None, 10).unwrap();
    rig.work.remember(&here, false, None, 20).unwrap();
    let mut shell = start_shell(&rig);
    rig.with(|io| shell.boot(io));
    assert!(shell.hub_open());
    rig.frames(&mut shell);
    let opens: Vec<PathBuf> = shell
        .hub_rows()
        .iter()
        .filter_map(|(row, _)| match row {
            HubRow::Open(path) => Some(path.clone()),
            HubRow::Remove(_)
            | HubRow::Star(_)
            | HubRow::Labels(_)
            | HubRow::Recover(_)
            | HubRow::Discard(_)
            | HubRow::Reveal(_)
            | HubRow::Button(_) => None,
        })
        .collect();
    assert_eq!(opens, [here.clone(), gone.clone()], "newest first");

    // A card whose file is gone stays, greyed: a click opens nothing,
    // and its Remove takes it off the list at once.
    let card = |shell: &Shell, want: &HubRow| {
        shell
            .hub_rows()
            .iter()
            .find(|(row, _)| row == want)
            .map(|(_, rect)| *rect)
            .unwrap()
    };
    let click = |rig: &mut Rig, shell: &mut Shell, at: egui::Pos2| {
        let ctx = rig.ctx.clone();
        for events in [
            vec![egui::Event::PointerMoved(at)],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ] {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1440.0, 900.0))),
                events,
                ..egui::RawInput::default()
            };
            rig.with(|io| {
                ctx.run_ui(raw, |ui| shell.ui(ui, io, Instant::now()))
                    .drop_without_applying_deltas();
            });
        }
    };
    let at = card(&shell, &HubRow::Open(gone.clone())).center_top() + vec2(0.0, 20.0);
    click(&mut rig, &mut shell, at);
    assert!(
        !rig.requests
            .iter()
            .any(|request| matches!(request, ShellRequest::OpenFile(_))),
        "{:?}",
        rig.requests
    );
    let at = card(&shell, &HubRow::Remove(gone.clone())).center();
    click(&mut rig, &mut shell, at);
    assert!(
        rig.requests
            .iter()
            .any(|request| matches!(request, ShellRequest::Forget(path) if *path == gone)),
        "{:?}",
        rig.requests
    );
    // A file that is there opens.
    rig.requests.clear();
    let at = card(&shell, &HubRow::Open(here.clone())).center_top() + vec2(0.0, 20.0);
    click(&mut rig, &mut shell, at);
    assert!(
        rig.requests
            .iter()
            .any(|request| matches!(request, ShellRequest::OpenFile(path) if *path == here)),
        "{:?}",
        rig.requests
    );
    let _ = sue_platform::fs::remove_dir_all(&root);
}

#[test]
fn the_silver_of_start_reads_in_every_shipped_theme() {
    for preset in sue_rice::builtin_presets() {
        let mut rice = RiceSchema::new();
        crate::register_rice(&mut rice).unwrap();
        let theme = Theme::from_rice(&rice).with_preset(&preset);
        let silver = theme.silver();
        assert_ne!(silver, theme.text, "{}", preset.id);
        assert!(
            crate::ui::contrast(silver, theme.surface(0)) >= crate::ui::EDGE_CONTRAST,
            "{}",
            preset.id
        );
    }
}

#[test]
fn fixed_interface_scale_ignores_monitor_size_but_keeps_native_dpi() {
    let mut rig = Rig::new(&Launchpad::new());
    let ctx = rig.ctx.clone();
    for (choice, zoom) in [
        (None, 0.90),
        (Some("75"), 0.675),
        (Some("100"), 0.90),
        (Some("110"), 0.99),
        (Some("200"), 1.8),
    ] {
        if let Some(choice) = choice {
            rig.world
                .rice
                .set(
                    crate::scale::UI_SCALE_KEY,
                    RiceValue::Text(choice.to_owned()),
                )
                .unwrap();
        }
        let mut shell = start_shell(&rig);
        for (height, native) in [(2160.0, 1.0), (1080.0, 2.0), (1440.0, 1.5)] {
            // egui applies a requested zoom at the start of the next frame.
            for _ in 0..2 {
                let mut raw = egui::RawInput::default();
                let viewport = raw.viewports.entry(raw.viewport_id).or_default();
                viewport.monitor_size = Some(vec2(2560.0, height));
                viewport.native_pixels_per_point = Some(native);
                ctx.run_ui(raw, |ui| shell.apply_scale(ui.ctx()))
                    .drop_without_applying_deltas();
            }
            assert!((ctx.zoom_factor() - zoom).abs() < f32::EPSILON);
            assert!((ctx.pixels_per_point() - native * zoom).abs() < f32::EPSILON);
        }
    }
}

#[test]
fn interface_scale_waits_for_the_last_touch_in_a_gesture() {
    let mut rig = Rig::new(&Launchpad::new());
    let ctx = rig.ctx.clone();
    let mut shell = start_shell(&rig);
    rig.frames(&mut shell);
    assert!((ctx.zoom_factor() - 0.9).abs() < f32::EPSILON);
    let touch = |id, phase| egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos: egui::pos2(60.0 + 20.0 * id as f32, 200.0),
        force: None,
    };
    let frame = |shell: &mut Shell, events| {
        let raw = egui::RawInput {
            events,
            ..Default::default()
        };
        ctx.run_ui(raw, |ui| shell.apply_scale(ui.ctx()))
            .drop_without_applying_deltas();
    };
    use egui::TouchPhase::{End, Start};
    frame(&mut shell, vec![touch(1, Start), touch(2, Start)]);
    shell.config.ui_scale = crate::scale::UiScale::parse("150");
    frame(&mut shell, vec![touch(1, End)]);
    frame(&mut shell, Vec::new());
    assert!((ctx.zoom_factor() - 0.9).abs() < f32::EPSILON);
    frame(&mut shell, vec![touch(2, End)]);
    frame(&mut shell, Vec::new());
    assert!((ctx.zoom_factor() - 1.35).abs() < f32::EPSILON);
}

#[test]
fn the_interface_scale_applies_at_once_after_the_pointer_lets_go_and_on_start() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut launchpad = Launchpad::new();
    let probe = Arc::clone(&seen);
    launchpad
        .register(move || Box::new(Layouts(Arc::clone(&probe))))
        .unwrap();
    let mut rig = Rig::new(&launchpad);
    let config = |rig: &Rig| WmConfig::from_rice(&rig.world.rice).unwrap();
    let mut shell = Shell::new(
        config(&rig),
        Theme::from_rice(&rig.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    rig.frames(&mut shell);
    assert!((rig.ctx.zoom_factor() - 0.9).abs() < f32::EPSILON);
    // Settings changes the scale: the theme stays the same, the scale
    // still follows (it used to wait for a change of theme).
    rig.world
        .rice
        .set("display.ui_scale", RiceValue::Text("150".to_owned()))
        .unwrap();
    let theme = Theme::from_rice(&rig.world.rice);
    assert_eq!(&theme, shell.theme(), "only the scale changed");
    shell.apply_config(config(&rig), theme, HardwareProfile::Balanced);
    // Held while the pointer is down (the slider being dragged).
    let ctx = rig.ctx.clone();
    let held = |down: bool| egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1440.0, 900.0))),
        events: vec![egui::Event::PointerButton {
            pos: egui::pos2(10.0, 10.0),
            button: egui::PointerButton::Primary,
            pressed: down,
            modifiers: egui::Modifiers::NONE,
        }],
        ..egui::RawInput::default()
    };
    rig.with(|io| {
        ctx.run_ui(held(true), |ui| shell.ui(ui, io, Instant::now()))
            .drop_without_applying_deltas();
    });
    assert!((ctx.zoom_factor() - 0.9).abs() < f32::EPSILON, "held");
    rig.with(|io| {
        ctx.run_ui(held(false), |ui| shell.ui(ui, io, Instant::now()))
            .drop_without_applying_deltas();
    });
    rig.frames(&mut shell);
    assert!((ctx.zoom_factor() - 1.35).abs() < f32::EPSILON, "applied");
    // Egui's own Ctrl+Minus no longer changes it behind the rice's back.
    assert!(!ctx.options(|options| options.zoom_with_keyboard));
    // A new start reads it from the rice.
    let mut next = Rig::new(&launchpad);
    next.world
        .rice
        .set("display.ui_scale", RiceValue::Text("125".to_owned()))
        .unwrap();
    let mut shell = Shell::new(
        config(&next),
        Theme::from_rice(&next.world.rice),
        HardwareProfile::Balanced,
        60,
        FormFactor::Desktop,
    );
    next.frames(&mut shell);
    assert!((next.ctx.zoom_factor() - 1.125).abs() < f32::EPSILON);
}
