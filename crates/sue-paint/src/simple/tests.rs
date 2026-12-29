//! Touch geometry and real pointer paths through the Simple strip and More.

use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Role};
use sue_wm::ui::Density;

use super::strip::{Key, Layout};
use super::*;
use crate::canvas::with_test_layers;

#[test]
fn strip_stays_inside_the_safe_area_and_outside_the_page() {
    for width in [
        205.,
        249.,
        250.,
        299.,
        300.,
        320. / 0.9,
        390. / 0.9,
        603.,
        604.,
        744.,
        1024. / 0.9,
        1500.,
    ] {
        for height in [184., 376., 458., 832.] {
            let full = Rect::from_min_size(pos2(33., 61.), vec2(width, height));
            for sliders in [false, true] {
                let layout = Layout::new(full, sliders);
                assert_eq!(layout.canvas.top(), full.top());
                assert_eq!(layout.canvas.bottom(), layout.band.top());
                assert_eq!(layout.band.bottom(), full.bottom());
                assert!(layout.band.height() <= if height < 440. { 60.01 } else { 128.01 });
                if height < width {
                    assert!(layout.band.height() <= 72.01);
                }
                let count = layout.buttons().count();
                assert_eq!(
                    count,
                    if width < 250. {
                        4
                    } else if width < 300. {
                        5
                    } else {
                        6
                    }
                );
                assert_eq!(
                    layout.sliders.is_some(),
                    sliders && (width >= 604. || (width >= 236. && height >= width.max(460.)))
                );
                let mut taken = Vec::new();
                for rect in layout.buttons().map(|(_, rect)| rect).chain(layout.sliders) {
                    assert!(rect.width() * 0.9 >= 44. && rect.height() * 0.9 >= 44.);
                    assert!(layout.band.expand(0.01).contains_rect(rect));
                    assert!(!layout.canvas.intersects(rect.shrink(0.01)));
                    assert!(
                        taken
                            .iter()
                            .all(|prior| !rect.shrink(0.01).intersects(*prior))
                    );
                    taken.push(rect);
                }
            }
        }
    }
}

struct Screen {
    ctx: Context,
    body: Rect,
    tick: u32,
}

impl Screen {
    fn new(theme: &Theme, width: f32, height: f32) -> Self {
        let ctx = Context::default();
        theme.apply(&ctx, None, None);
        ctx.enable_accesskit();
        Self {
            ctx,
            body: Rect::from_min_size(Pos2::ZERO, vec2(width, height)),
            tick: 0,
        }
    }

    fn step(
        &mut self,
        events: Vec<Event>,
        mut draw: impl FnMut(&mut Ui),
    ) -> Vec<(Role, String, Rect)> {
        self.tick += 1;
        let input = RawInput {
            screen_rect: Some(self.body),
            time: Some(f64::from(self.tick) / 60.),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            Density::Touch.scope(ui, |ui| draw(ui));
        });
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .unwrap()
            .nodes
            .into_iter()
            .filter_map(|(_, node)| {
                let r = node.bounds()?;
                let rect = Rect::from_min_max(
                    pos2(r.x0 as f32, r.y0 as f32),
                    pos2(r.x1 as f32, r.y1 as f32),
                );
                Some((node.role(), node.label()?.to_owned(), rect))
            })
            .collect()
    }

    fn pointer(&mut self, start: Pos2, end: Pos2, mut draw: impl FnMut(&mut Ui)) {
        for pressed in [true, false] {
            let pos = if pressed { start } else { end };
            self.step(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                &mut draw,
            );
            if pressed && start != end {
                self.step(vec![Event::PointerMoved(end)], &mut draw);
            }
        }
    }
}

#[test]
fn tapping_labels_swaps_back_to_the_prior_brush_and_opens_the_expected_sheet() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        let depth = cx.history.depth();
        let mut screen = Screen::new(theme, 390. / 0.9, 820.);
        let layout = Layout::new(screen.body, true);
        paint.toolbox.pick(Tool::Pencil);
        let names = screen.step(vec![], |ui| paint.paint_strip(ui, &layout, theme));
        let buttons: Vec<_> = names
            .iter()
            .filter(|(role, _, _)| *role == Role::Button)
            .collect();
        assert_eq!(buttons.len(), 6);
        assert!(buttons.iter().all(|(_, name, rect)| !name.is_empty()
            && rect.width() >= 50.
            && rect.height() >= 50.));
        let mut tap = |paint: &mut SuePaint, key| {
            let (_, rect) = layout.buttons().find(|(id, _)| *id == key).unwrap();
            let label = pos2(rect.center().x, rect.bottom() - 9.);
            screen.pointer(label, label, |ui| paint.paint_strip(ui, &layout, theme));
        };
        tap(paint, Key::Eraser);
        assert_eq!(paint.toolbox.tool(), Tool::Eraser);
        tap(paint, Key::Brush);
        assert_eq!(paint.toolbox.tool(), Tool::Pencil);
        assert_eq!(paint.sheet, None);
        for (key, sheet) in [
            (Key::Brush, Sheet::Pens),
            (Key::Color, Sheet::Color),
            (Key::Layers, Sheet::Layers),
            (Key::More, Sheet::More),
            (Key::Size, Sheet::ToolSettings),
        ] {
            paint.sheet = None;
            tap(paint, key);
            assert_eq!(paint.sheet, Some(sheet));
        }
        assert_eq!(paint.tool_tab, 2);
        paint.sheet = None;
        paint.toolbox.pick(Tool::Hand);
        tap(paint, Key::Size);
        assert_eq!(paint.tool_tab, 1);
        assert_eq!(paint.sheet, Some(Sheet::ToolSettings));
        assert_eq!(depth, cx.history.depth());
    });
}

#[test]
fn eraser_returns_to_a_promoted_preset_and_rechecks_the_slot_name() {
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        let mut screen = Screen::new(theme, 370., 750.);
        let layout = Layout::new(screen.body, false);
        paint.toolbox.pick(Tool::Pen);
        let home = paint.toolbox.current_slot();
        paint.toolbox.duplicate_sub(Tool::Pen, 0);
        let preset = paint.toolbox.picked(Tool::Pen);
        let slot = paint.toolbox.promote_sub(home, preset, usize::MAX).unwrap();
        assert_eq!(paint.toolbox.current_slot(), slot);
        paint.toolbox.current_mut().tip.size = 37.5;
        screen.step(vec![], |ui| paint.paint_strip(ui, &layout, theme));
        let mut tap = |paint: &mut SuePaint, key| {
            let point = layout
                .buttons()
                .find(|(id, _)| *id == key)
                .unwrap()
                .1
                .center();
            screen.pointer(point, point, |ui| paint.paint_strip(ui, &layout, theme));
        };
        tap(paint, Key::Eraser);
        assert_eq!(paint.toolbox.tool(), Tool::Eraser);
        tap(paint, Key::Brush);
        assert_eq!(paint.toolbox.current_slot(), slot);
        assert_eq!(paint.toolbox.current().tip.size, 37.5);

        // Switch to Studio while erasing. Its swap button shares the return slot.
        tap(paint, Key::Eraser);
        paint.swap_eraser();
        assert_eq!(paint.toolbox.current_slot(), slot);

        tap(paint, Key::Eraser);
        assert!(paint.toolbox.rename_slot(slot, "Replacement"));
        tap(paint, Key::Eraser);
        assert_eq!(paint.toolbox.current_slot(), home);
        assert_eq!(paint.toolbox.tool(), Tool::Pen);
    });
}

#[test]
fn eraser_from_all_tools_returns_to_the_previous_drawing_tool() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        paint.toolbox.pick(Tool::Pencil);
        paint.sheet = Some(Sheet::Tools);
        let mut screen = Screen::new(theme, 398., 863.);
        let body = screen.body;
        let mut draw = |ui: &mut Ui| {
            paint.phone_sheet(ui, body, Sheet::Tools, cx, theme, &mut None);
        };
        for _ in 0..6 {
            screen.step(vec![], &mut draw);
        }
        let nodes = screen.step(vec![], &mut draw);
        let point = nodes
            .iter()
            .find(|(role, name, _)| *role == Role::Button && name == &Tool::Eraser.label())
            .unwrap()
            .2
            .center();
        assert!(body.contains(point));
        screen.pointer(point, point, draw);
        assert_eq!(paint.sheet, None);
        assert_eq!(paint.toolbox.tool(), Tool::Eraser);
        paint.swap_eraser();
        assert_eq!(paint.toolbox.tool(), Tool::Pencil);
    });
}

#[test]
fn more_reaches_tools_presets_and_the_existing_edit_commands() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        for (title, sheet) in [
            (tr!("simple-all-tools"), Sheet::Tools),
            (tr!("simple-presets"), Sheet::ToolSettings),
        ] {
            paint.sheet = Some(Sheet::More);
            let mut screen = Screen::new(theme, 345., 1350.);
            let mut draw = |ui: &mut Ui| {
                assert!(paint.simple_more(ui, cx, theme).is_none());
            };
            let nodes = screen.step(vec![], &mut draw);
            let row = |name: &str| {
                nodes
                    .iter()
                    .find(|(role, label, _)| *role == Role::ListBoxOption && label == name)
                    .unwrap()
                    .2
            };
            for edit in EDIT {
                assert!(row(&crate::commands::registry().label(edit).unwrap()).is_positive());
            }
            let point = row(&title).center();
            screen.pointer(point, point, draw);
            assert_eq!(paint.sheet, Some(sheet));
        }
        assert_eq!(paint.tool_tab, 0);
    });
}

#[test]
fn compact_studio_sliders_respect_a_locked_tip_after_switching_modes() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        paint.touch.handheld = true;
        for locked in [true, false] {
            let sub = paint.toolbox.current_mut();
            sub.locked = locked;
            sub.tip.size = 10.;
            sub.tip.opacity = 1.;
            let mut screen = Screen::new(theme, 398., 863.);
            let body = screen.body;
            let mut draw = |ui: &mut Ui| paint.studio_frame(ui, body, cx, theme);
            screen.step(vec![], &mut draw);
            let nodes = screen.step(vec![], &mut draw);
            for label in [tr!("size-2"), tr!("opacity")] {
                let lane = nodes
                    .iter()
                    .find(|(role, name, _)| *role == Role::Slider && name == &label)
                    .unwrap()
                    .2;
                let start = lane.center();
                screen.pointer(start, start + vec2(0., lane.height() * 0.3), &mut draw);
            }
            let sub = paint.toolbox.current();
            assert_eq!(sub.locked, locked);
            assert_eq!(sub.tip.size == 10., locked);
            assert_eq!(sub.tip.opacity == 1., locked);
        }
    });
}

#[test]
fn touch_sliders_drag_independently_and_respect_a_locked_tip() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    with_test_layers(vec![(vec![0; 80 * 40 * 4], false)], |paint, cx, _| {
        let theme = cx.theme;
        for (width, height) in [(330., 680.), (924., 320.)] {
            for locked in [true, false] {
                let sub = paint.toolbox.current_mut();
                sub.locked = locked;
                sub.tip.opacity = 1.;
                sub.tip.size = 10.;
                let mut screen = Screen::new(theme, width, height);
                let row = Layout::new(screen.body, true).sliders.unwrap();
                let mut draw = |ui: &mut Ui| paint.simple_sliders(ui, row, theme);
                let nodes = screen.step(vec![], &mut draw);
                let bars: Vec<_> = nodes
                    .iter()
                    .filter(|(role, _, _)| *role == Role::Slider)
                    .collect();
                assert_eq!(bars.len(), 2);
                let opacity = bars
                    .iter()
                    .find(|(_, name, _)| name == &tr!("opacity"))
                    .unwrap()
                    .2;
                assert!(opacity.height() >= 49.);
                let start = opacity.center();
                screen.pointer(start, start - vec2(26., 0.), draw);
                let tip = &paint.toolbox.current().tip;
                assert_eq!(tip.size, 10.);
                assert_eq!(tip.opacity == 1., locked);
            }
        }
    });
}
