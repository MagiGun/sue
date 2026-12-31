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
fn draw_on_phone_undo_and_redo_track_the_blank_canvas_and_leave_warning() {
    let mut d = TouchDriver::launcher("draw-undo-phone", "phone", "simple", vec2(398., 863.));
    home(&mut d);
    press(&mut d, 1, "Draw");
    let id = AppletId::new(sue_paint::ID).unwrap();
    let picture = d.runtime.applets.get(&id).unwrap().focus().unwrap();
    let protected = |d: &TouchDriver| {
        d.runtime.applets.holds_preview()
            || d.runtime
                .applets
                .iter()
                .any(|(_, applet)| !applet.unsaved(&d.runtime.engine.world.arena).is_empty())
    };
    let ink = |d: &TouchDriver| {
        let arena = &d.runtime.engine.world.arena;
        let top = sue_paint::doc::layers(arena, picture)
            .into_iter()
            .rev()
            .find_map(|layer| sue_paint::doc::raster(arena, layer.id))
            .unwrap();
        top.bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    };
    assert!(!protected(&d) && !ink(&d));
    let canvas = d
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect;
    let from = canvas.center() - vec2(56., 16.);
    let to = canvas.center() + vec2(56., 16.);
    d.step(touch_down(2, from, Some(0.65)));
    for i in 1..=10 {
        d.step(touch_move(
            2,
            from + (to - from) * (i as f32 / 10.),
            Some(0.65),
        ));
    }
    let mut up = touch_up(2, to);
    up.push(egui::Event::PointerGone);
    d.step(up);
    d.settle(24);
    assert!(ink(&d) && protected(&d));
    press(&mut d, 3, &sue_lang::text("paint", "undo"));
    assert!(!ink(&d));
    assert!(
        !protected(&d),
        "undo restored the blank, including its save state"
    );
    press(&mut d, 4, &sue_lang::text("paint", "redo"));
    assert!(ink(&d) && protected(&d));
}

#[test]
fn touch_start_offers_only_canvas_presets_even_after_visiting_projects() {
    for (form, mode, size) in [
        ("phone", "simple", vec2(320., 568.)),
        ("phone", "studio", vec2(740., 360.)),
        ("tablet", "studio", vec2(768., 1024.)),
    ] {
        let mut d = TouchDriver::launcher(&format!("blank-home-{form}-{mode}"), form, mode, size);
        home(&mut d);
        let expected = d.runtime.shell.start_templates().to_vec();
        assert_eq!(expected.len(), 12);
        assert!(expected.iter().all(|(key, _)| !key.starts_with("sample.")));
        let first = expected
            .iter()
            .find(|(key, _)| key == "Illustration")
            .unwrap()
            .1;
        assert!(first.height() >= 52. && first.bottom() < d.rect("Draw").top());
        for label in ["starter-evening", "starter-crossing"] {
            let sample = sue_lang::text("paint", label);
            assert!(!d.told.iter().any(|(name, _, _)| name.contains(&sample)));
        }
        press(&mut d, 1, "Projects");
        assert!(d.runtime.shell.start_templates().is_empty());
        press(&mut d, 2, "Home");
        assert_eq!(d.runtime.shell.start_templates(), expected.as_slice());
        d.finger(3, first.center(), first.center());
        let paint = AppletId::new(sue_paint::ID).unwrap();
        assert_eq!(d.runtime.shell.page(), Some(&paint));
        let id = d.runtime.applets.get(&paint).unwrap().focus().unwrap();
        let layers = sue_paint::doc::layers(&d.runtime.engine.world.arena, id);
        assert!(!layers.is_empty() && layers.len() <= 2);
        assert!(d.runtime.project().is_none());
    }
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
        assert_eq!(d.runtime.shell.start_templates().len(), 12);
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
    assert_eq!(d.runtime.shell.start_templates().len(), 12);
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
fn projects_uses_the_text_committed_in_the_same_frame_as_enter() {
    use sue_wm::HubRow;
    for (form, size, hit) in [
        ("phone", vec2(390., 844.), true),
        ("tablet", vec2(768., 1024.), false),
    ] {
        let mut d = TouchDriver::launcher(&format!("submit-{form}"), form, "simple", size);
        std::fs::create_dir_all(&d.root).unwrap();
        for name in ["Orchid.png", "River.png"] {
            let path = d.root.join(name);
            std::fs::write(&path, sue_io::encode_png_rgba(4, 4, &[210; 64]).unwrap()).unwrap();
            d.runtime.request(
                ShellRequest::Remember { path, saved: true },
                &mut NoTextures,
                d.now,
            );
        }
        home(&mut d);
        press(&mut d, 1, "Projects");
        // Query the second entry regardless of how equal timestamps sort.
        let second = d
            .runtime
            .shell
            .hub_rows()
            .iter()
            .filter_map(|(row, _)| match row {
                HubRow::Open(path) => Some(path),
                _ => None,
            })
            .nth(1)
            .unwrap()
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let search = d.runtime.shell.start_search().unwrap().center();
        d.finger(2, search, search);
        assert!(d.ctx.text_edit_focused());
        d.step(vec![
            egui::Event::Text(if hit {
                second.clone()
            } else {
                "no-such-picture".into()
            }),
            key(egui::Key::Enter, egui::Modifiers::NONE),
        ]);
        d.settle(12);
        if hit {
            let id = AppletId::new(sue_paint::ID).unwrap();
            assert_eq!(d.runtime.shell.page(), Some(&id));
            let picture = d.runtime.applets.get(&id).unwrap().focus().unwrap();
            let arena = &d.runtime.engine.world.arena;
            assert_eq!(arena.get_by_id(picture).unwrap().name(), second);
        } else {
            assert!(d.runtime.shell.hub_open());
            assert!(
                !d.runtime
                    .shell
                    .hub_rows()
                    .iter()
                    .any(|(row, _)| matches!(row, HubRow::Open(_)))
            );
        }
    }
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

#[test]
fn back_to_canvas_names_the_saved_file_like_projects_does() {
    let row = |d: &TouchDriver| {
        d.told
            .iter()
            .filter_map(|(label, _, _)| label.strip_prefix("Back to canvas, "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for (form, mode, size) in [
        ("phone", "simple", vec2(398., 863.)),
        ("tablet", "studio", vec2(768., 1024.)),
    ] {
        let mut d = TouchDriver::launcher(&format!("saved-name-{form}"), form, mode, size);
        home(&mut d);
        press(&mut d, 1, "Draw");
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let first = d.runtime.applets.get(&paint).unwrap().focus().unwrap();
        let save = |d: &mut TouchDriver, name: Option<&str>| {
            let paint = ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap());
            d.runtime.request(paint, &mut NoTextures, d.now);
            d.settle(4);
            let ask = ShellRequest::Command("file.save_as".to_owned());
            d.runtime.request(ask, &mut NoTextures, d.now);
            d.settle(4);
            if let Some(name) = name {
                let path = d.root.join(name);
                assert!(d.runtime.answer_pick(&path, &mut NoTextures, d.now));
                assert_eq!(d.runtime.project(), Some(path.as_path()));
            } else {
                let pick = d.runtime.pending_pick.take().unwrap();
                d.runtime.answered(pick, Picking::Cancelled);
            }
            home(d);
        };

        // Unsaved, and after a cancelled save, it keeps the canvas's name.
        home(&mut d);
        let unsaved = row(&d);
        assert_eq!(unsaved.len(), 1, "{unsaved:?}");
        let canvas = unsaved[0].clone();
        save(&mut d, None);
        assert_eq!(row(&d), unsaved);

        // Saved, both pages name the file; its folder stays out of it.
        save(&mut d, Some("Southbound 07.sue"));
        let saved = format!("Southbound 07 ({canvas})");
        assert_eq!(row(&d), [saved.as_str()]);
        press(&mut d, 2, "Projects");
        assert_eq!(row(&d), [saved.as_str()]);
        save(&mut d, Some("Northbound.sue"));
        assert_eq!(row(&d), [format!("Northbound ({canvas})")]);

        // A file named like its canvas is named once.
        save(&mut d, Some(&format!("{canvas}.sue")));
        assert_eq!(row(&d), [canvas.as_str()]);
        press(&mut d, 3, "Draw");
        let focus = d.runtime.applets.get(&paint).unwrap().focus();
        assert_eq!(focus, Some(first), "the same canvas comes back");
        let _ = std::fs::remove_dir_all(&d.root);
    }
}
