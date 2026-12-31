//! Drive the actual New body in the shared scroll host. Check its whole
//! layout, including controls below the initially visible viewport.

use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2, accesskit::Role, pos2, vec2};
use sue_wm::ui::{Answer, Dialog, DialogResponse};

struct Screen {
    context: egui::Context,
    theme: Theme,
    screen: Rect,
    touch: bool,
    tick: u32,
}

struct Body {
    origin: Pos2,
    room: f32,
    used: Rect,
}

struct Frame {
    dialog: DialogResponse<Body>,
    nodes: Vec<(Role, String, Rect)>,
}

impl Frame {
    fn control(&self, role: Role, name: &str) -> Rect {
        self.nodes
            .iter()
            .find(|(kind, label, _)| *kind == role && label == name)
            .unwrap_or_else(|| panic!("missing {role:?} {name}"))
            .2
    }

    fn fits(&self, screen: Rect, project: Project, touch: bool) {
        let body = &self.dialog.inner;
        assert!(
            body.used.right() <= body.origin.x + body.room + 1.,
            "{project:?} in {screen:?} expanded {:?} beyond {} points",
            body.used,
            body.room
        );
        let mut previous = Rect::NOTHING;
        for action in [Answer::Extra, Answer::Accept, Answer::Cancel] {
            let rect = self.dialog.button_rect(action).unwrap();
            assert!(
                screen.expand(0.5).contains_rect(rect),
                "{action:?} {rect:?}"
            );
            assert!(!rect.intersects(previous));
            if touch {
                assert!(rect.height() >= Density::Touch.min_hit());
            }
            previous = rect;
        }
    }
}

impl Screen {
    fn new(size: Vec2, touch: bool) -> Self {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut rice = sue_rice::RiceSchema::new();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = Theme::from_rice(&rice);
        theme.apply(&context, None, None);
        sue_wm::widgets::set_touch(&context, touch);
        Self {
            context,
            theme,
            screen: Rect::from_min_size(Pos2::ZERO, size),
            touch,
            tick: 0,
        }
    }

    fn frame(&mut self, new: &mut NewDialog, events: Vec<Event>, bottom: bool) -> Frame {
        self.tick += 1;
        let theme = &self.theme;
        let input = egui::RawInput {
            screen_rect: Some(self.screen),
            time: Some(f64::from(self.tick) / 60.),
            events,
            ..Default::default()
        };
        let mut dialog = None;
        let output = self.context.run_ui(input, |ui| {
            let double = new.project.is_comic() || new.project == Project::Animation;
            let title = tr!("new-2");
            dialog = Some(
                Dialog::new("test-new", &title, theme)
                    .width(if double { 880. } else { 560. })
                    .resizable()
                    .extra(tr!("register-preset"))
                    .accept(tr!("ok"))
                    .cancel()
                    .show(ui.ctx(), |ui| {
                        let room = ui.available_width();
                        let origin = ui.next_widget_position();
                        new_ui(ui, new, theme);
                        if bottom {
                            ui.scroll_to_cursor(Some(egui::Align::Max));
                        }
                        Body {
                            origin,
                            room,
                            used: ui.min_rect(),
                        }
                    }),
            );
        });
        let nodes = output
            .platform_output
            .accesskit_update
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .filter_map(|(_, node)| {
                let b = node.bounds()?;
                Some((
                    node.role(),
                    // AccessKit exposes static text through the value
                    // on labels. Controls still require their own name.
                    match node.role() {
                        Role::Label => node
                            .label()
                            .filter(|name| !name.trim().is_empty())
                            .or_else(|| node.value()),
                        _ => node.label(),
                    }?
                    .to_owned(),
                    Rect::from_min_max(
                        pos2(b.x0 as f32, b.y0 as f32),
                        pos2(b.x1 as f32, b.y1 as f32),
                    ),
                ))
            })
            .collect();
        output.drop_without_applying_deltas();
        Frame {
            dialog: dialog.unwrap(),
            nodes,
        }
    }

    fn settle(&mut self, new: &mut NewDialog) -> Frame {
        self.frame(new, Vec::new(), false);
        self.frame(new, Vec::new(), false);
        let frame = self.frame(new, Vec::new(), false);
        frame.fits(self.screen, new.project, self.touch);
        frame
    }

    fn click(&mut self, new: &mut NewDialog, pos: Pos2) -> Frame {
        let press = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        self.frame(new, vec![Event::PointerMoved(pos)], false);
        self.frame(new, vec![press(true)], false);
        self.frame(new, vec![press(false)], false)
    }
}

#[test]
fn studio_new_all_projects_fit_phones_including_more_and_animation_options() {
    for width in [320., 360., 412., 430.] {
        let mut screen = Screen::new(vec2(width, 712.), true);
        let mut new = NewDialog::new(&NewPicture::default());
        // The endless canvas first, as it has none of the settings below.
        for project in Project::ALL.into_iter().rev() {
            let before = screen.settle(&mut new);
            let tab = before.control(Role::Tab, &project.tab());
            assert!(tab.height() >= Density::Touch.min_hit());
            assert!(tab.width() >= Density::Touch.min_hit());
            screen.click(&mut new, tab.center());
            assert_eq!(new.project, project);
            if project == Project::Endless {
                // It has no size: a name and the color of its paper.
                let frame = screen.settle(&mut new);
                assert!(
                    frame
                        .nodes
                        .iter()
                        .all(|(role, ..)| { !matches!(role, Role::ComboBox | Role::RadioButton) })
                );
                continue;
            }
            new.more = true;
            new.moving = true;
            new.expression = Expression::Monochrome;
            new.time_unit = TimeUnit::SecondsFrames;
            new.rate = Rate::new(30_000, 1001);
            new.frames = 95;
            let frame = screen.settle(&mut new);
            let body = &frame.dialog.inner;
            let preset = frame.control(Role::ComboBox, &bare(tr!("preset")));
            assert!(preset.width() >= body.room - 1.);
            assert!(preset.height() >= Density::Touch.min_hit());
            let unit = frame.control(Role::ComboBox, &bare(tr!("unit")));
            assert!(
                unit.top() >= preset.bottom(),
                "Unit separated the preset name from its menu"
            );
            let expression = frame.control(Role::RadioButton, &Expression::Monochrome.label());
            assert!(expression.right() <= body.origin.x + body.room + 1.);
            assert_eq!(new.rate, Rate::new(30_000, 1001));
            assert_eq!(new.frames, 95);
        }
        let tab = screen
            .settle(&mut new)
            .control(Role::Tab, &tr!("animation"));
        screen.click(&mut new, tab.center());
        assert_eq!(new.preset, Some(animation_presets()[2].name()));
        new.overflow = Some(([2400, 1500], 4));
        let frame = screen.settle(&mut new);
        assert!(frame.dialog.inner.used.height() > screen.screen.height());
    }
}

#[test]
fn studio_new_touch_scroll_leaves_the_footer_and_exact_frame_rate_in_place() {
    for action in [Answer::Cancel, Answer::Accept, Answer::Extra] {
        let mut screen = Screen::new(vec2(320., 568.), true);
        let mut new = NewDialog::new(&NewPicture::default());
        new.choose(Project::Animation);
        new.overflow = Some(([2304, 1296], 4));
        new.time_unit = TimeUnit::SecondsFrames;
        new.rate = Rate::new(2997, 100);
        new.frames = 600;
        let first = screen.settle(&mut new);
        let button = first.dialog.button_rect(action).unwrap();
        screen.frame(&mut new, Vec::new(), true);
        // Let the host finish scrolling before tapping the footer.
        screen.tick += 60;
        let bottom = screen.settle(&mut new);
        assert!(bottom.dialog.inner.origin.y < first.dialog.inner.origin.y);
        assert_eq!(bottom.dialog.button_rect(action), Some(button));
        let response = screen.click(&mut new, button.center());
        assert_eq!(response.dialog.answer, Some(action));
        assert_eq!((new.rate, new.frames), (Rate::new(2997, 100), 600));
    }
}

#[test]
fn studio_new_wide_animation_keeps_one_tab_strip_and_side_by_side_forms() {
    for (size, touch) in [(vec2(1400., 900.), false), (vec2(1024., 768.), true)] {
        let mut screen = Screen::new(size, touch);
        let mut new = NewDialog::new(&NewPicture::default());
        new.choose(Project::Animation);
        let frame = screen.settle(&mut new);
        let tab = |project: Project| frame.control(Role::Tab, &project.tab());
        assert_eq!(
            tab(Project::Illustration).top(),
            tab(Project::Animation).top()
        );
        let name = frame.control(Role::Label, &bare(tr!("file-name")));
        let time = frame.control(Role::Label, &tr!("timeline-name"));
        assert!(time.left() > name.right() + frame.dialog.inner.room * 0.25);
    }
}
