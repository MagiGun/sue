//! Real finger sequences on Sue START, including a drag past the pinned bar.
use super::*;

fn home(d: &mut TouchDriver) {
    d.runtime.request(ShellRequest::Hub, &mut NoTextures, d.now);
    d.settle(8);
    assert!(d.runtime.shell.hub_open());
}

fn press(d: &mut TouchDriver, id: u64, label: &str) {
    let hit = d.rect(label);
    assert!(
        hit.height() >= 43.5 && hit.width() >= 43.5,
        "{label}: {hit:?}"
    );
    assert!(
        egui::Rect::from_min_size(Pos2::ZERO, d.size).contains(hit.center()),
        "{label}: {hit:?}"
    );
    d.finger(id, hit.center(), hit.center());
}

#[test]
fn touch_start_routes_fingers_without_drawing_through_the_navigation_bar() {
    for (form, mode, size) in [
        ("phone", "simple", vec2(390., 844.)),
        ("tablet", "studio", vec2(768., 1024.)),
    ] {
        let mut d = TouchDriver::new(&format!("start-nav-{form}"), form, mode, size);
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let focus = |rt: &Runtime| rt.applets.get(&paint).and_then(|p| p.focus());
        let current = focus(&d.runtime).unwrap();
        home(&mut d);
        let hit = d.rect("Draw");
        let icons = ["Home", "Projects", "Draw", "Open", "More"];
        for (i, label) in icons.iter().enumerate() {
            let r = d.rect(label);
            assert!(r.height() >= 52. && r.width() >= 52., "{label}: {r:?}");
            assert!(r.center().y > size.y - 50.);
            if i > 0 {
                assert!(d.rect(icons[i - 1]).right() < r.left());
            }
        }
        press(&mut d, 1, "Projects");
        assert!(d.runtime.shell.start_templates().is_empty());
        assert_eq!(d.rect("Draw"), hit);
        assert!(
            d.told
                .iter()
                .any(|(label, area, _)| label.starts_with("Back to canvas, ")
                    && area.height() >= 50.),
            "the current unsaved project remains reachable"
        );
        assert!(d.find("Open file").is_some() || d.runtime.shell.start_search().is_some());
        press(&mut d, 2, "More");
        assert!(d.runtime.shell.start_templates().is_empty());
        assert!(d.find("Settings").is_some());
        assert!(d.find("Show Sue START at launch").is_some());
        press(&mut d, 3, "Home");
        assert_eq!(d.runtime.shell.start_templates().len(), 9);
        d.size = vec2(700., 320.);
        d.settle(10);
        let before = d.rect("Draw");
        let first_y = d.runtime.shell.start_templates()[0].1.top();
        let history = d.runtime.engine.history.depth();
        let revision = d.runtime.engine.world.arena.revision();
        let from = pos2(258., before.top() - 26.);
        let to = pos2(259., 76.);
        d.finger(4, from, to);
        assert_eq!(before, d.rect("Draw"));
        assert!(
            d.runtime.shell.start_templates()[0].1.top() < first_y - 35.,
            "content should scroll in landscape"
        );
        assert_eq!(d.runtime.engine.history.depth(), history);
        assert_eq!(d.runtime.engine.world.arena.revision(), revision);
        assert_eq!(focus(&d.runtime), Some(current));
        press(&mut d, 5, "Draw");
        assert!(!d.runtime.shell.hub_open());
        assert_eq!(focus(&d.runtime), Some(current));
    }
}

#[test]
fn high_scale_still_has_a_route_to_home_open_and_settings() {
    let mut d = TouchDriver::new("start-large-phone", "phone", "simple", vec2(390., 844.));
    d.runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::scale::UI_SCALE_KEY,
            sue_rice::RiceValue::Text("200".into()),
        )
        .unwrap();
    d.size = vec2(334., 692.) / 1.8;
    home(&mut d);
    press(&mut d, 1, "Projects");
    press(&mut d, 2, "Home");
    assert_eq!(d.runtime.shell.start_templates().len(), 9);
    press(&mut d, 3, "More");
    assert!(d.find("Open").is_some());
    press(&mut d, 4, "Home");
    press(&mut d, 5, "Draw");
    assert!(!d.runtime.shell.hub_open());
    press(&mut d, 6, "More");
    assert!(d.find("Save").is_some());
    d.step(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    d.settle(18);
    press(&mut d, 7, "Back");
    assert!(d.runtime.shell.hub_open());
    press(&mut d, 8, "Settings");
    assert!(d.runtime.shell.window().is_some());
}

#[test]
fn studio_keeps_back_and_fullscreen_large_when_other_commands_move_to_menus() {
    let mut d = TouchDriver::new("studio-header-large", "phone", "studio", vec2(390., 844.));
    d.runtime
        .engine
        .world
        .rice
        .set(
            sue_wm::scale::UI_SCALE_KEY,
            sue_rice::RiceValue::Text("200".into()),
        )
        .unwrap();
    d.size = vec2(334., 692.) / 1.8;
    d.settle(12);
    let back = d.rect("Back");
    let full = d.rect("Fullscreen");
    assert!(back.width() >= 43.5 && full.width() >= 43.5 && back.right() <= full.left());
    press(&mut d, 1, "Fullscreen");
    press(&mut d, 2, "Leave fullscreen");
    press(&mut d, 3, "Menus");
    assert!(d.find("Save").is_some());
    assert!(d.find("Draw with Fingers").is_some());
}

#[test]
fn project_filters_survive_switches_and_home_opens_the_real_recent_project() {
    use sue_wm::HubRow;
    let mut d = TouchDriver::launcher("touch-recent", "phone", "simple", vec2(390., 844.));
    std::fs::create_dir_all(&d.root).unwrap();
    let path = d.root.join("Sky.png");
    std::fs::write(&path, sue_io::encode_png_rgba(4, 4, &[210; 64]).unwrap()).unwrap();
    d.runtime.request(
        ShellRequest::Remember {
            path: path.clone(),
            saved: true,
        },
        &mut NoTextures,
        d.now,
    );
    home(&mut d);
    let recent = |driver: &TouchDriver| hub_row(&driver.runtime, &HubRow::Open(path.clone()));
    assert!(recent(&d).is_some());
    press(&mut d, 1, "Projects");
    let stars = d
        .runtime
        .shell
        .start_library_control("favorites")
        .unwrap()
        .center();
    d.finger(2, stars, stars);
    assert!(recent(&d).is_none());
    press(&mut d, 3, "Home");
    assert!(recent(&d).is_some());
    assert!(hub_row(&d.runtime, &HubRow::Remove(path.clone())).is_some());
    press(&mut d, 4, "Projects");
    assert!(recent(&d).is_none());
    press(&mut d, 5, "Home");
    let at = recent(&d).unwrap().center();
    d.finger(6, at, at);
    assert_eq!(
        d.runtime.shell.page().map(AppletId::as_str),
        Some(sue_paint::ID)
    );
    assert!(!d.runtime.work().is_favorite(&path));
}

#[test]
fn keyboard_can_enter_more_and_return_to_its_tab() {
    let mut d = TouchDriver::launcher("touch-more-keys", "phone", "simple", vec2(390., 844.));
    home(&mut d);
    press(&mut d, 1, "More");
    let tab = d.rect("More");
    let first = d
        .runtime
        .shell
        .start_buttons()
        .iter()
        .find(|b| b.0 == sue_wm::StartButton::New)
        .unwrap()
        .1;
    let last = d.rect("Show Sue START at launch");
    let focus = |d: &TouchDriver| {
        d.ctx
            .memory(|m| m.focused())
            .and_then(|id| d.ctx.read_response(id))
            .map(|r| r.rect)
    };
    let arrow = |d: &mut TouchDriver, k| {
        d.step(vec![key(k, egui::Modifiers::NONE)]);
        d.settle(4);
    };
    assert_eq!(focus(&d), Some(tab));
    arrow(&mut d, egui::Key::ArrowUp);
    assert_eq!(focus(&d), Some(first));
    for _ in 0..10 {
        if focus(&d) == Some(last) {
            break;
        }
        arrow(&mut d, egui::Key::ArrowDown);
    }
    assert_eq!(focus(&d), Some(last));
    arrow(&mut d, egui::Key::ArrowDown);
    assert_eq!(focus(&d), Some(tab));
}
