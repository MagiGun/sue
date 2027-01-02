//! Sue Paint's touch modes driven through real frames: Draw with Fingers,
//! the touch gesture settings, Studio Mode's edge key bar and command bar,
//! and Simple Mode on a phone. Controls are found by the name they give
//! assistive technology and where the frame put them, never by a fixed
//! position.

use super::*;
use egui::pos2;

mod actions;
mod back;
mod launcher;
mod mobile;
mod navigation;
mod sheets;
mod workspace;

/// One control a frame told assistive technology about: its name, where
/// it is and whether it is on.
type Told = (String, egui::Rect, Option<bool>);

/// Sue Paint in a window of `size` with the layout `interface` (`tablet`,
/// `phone`) and the touch layout `mode` (`simple`, `studio`), a picture
/// open, driven a frame at a time.
struct TouchDriver {
    runtime: Runtime,
    ctx: egui::Context,
    now: Instant,
    root: PathBuf,
    size: egui::Vec2,
    /// What the last frame told assistive technology.
    told: Vec<Told>,
    /// Text target reported to the platform on this specific frame.
    ime: Option<egui::Rect>,
}

impl TouchDriver {
    fn launcher(tag: &str, interface: &str, mode: &str, size: egui::Vec2) -> Self {
        let (mut runtime, root) = runtime(tag);
        for (key, value) in [
            ("display.interface", interface),
            (sue_paint::simple::MODE_KEY, mode),
        ] {
            runtime
                .engine
                .world
                .rice
                .set(key, sue_rice::RiceValue::Text(value.to_owned()))
                .unwrap();
        }
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let now = Instant::now();
        frames(&mut runtime, &ctx, size, now, |_| Vec::new());
        let mut driver = Self {
            runtime,
            ctx,
            now,
            root,
            size,
            told: Vec::new(),
            ime: None,
        };
        driver.settle(6);
        driver
    }

    fn new(tag: &str, interface: &str, mode: &str, size: egui::Vec2) -> Self {
        let mut driver = Self::launcher(tag, interface, mode, size);
        driver.runtime.request(
            ShellRequest::Open(AppletId::new(sue_paint::ID).unwrap()),
            &mut NoTextures,
            driver.now,
        );
        frames(&mut driver.runtime, &driver.ctx, size, driver.now, |_| {
            Vec::new()
        });
        driver
            .runtime
            .with_context(&mut NoTextures, driver.now, |cx| {
                sue_paint::sample_picture(cx, 320, 240)
            });
        driver.settle(30);
        driver
    }

    /// One frame with `events`.
    fn step(&mut self, events: Vec<egui::Event>) {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            time: Some(self.ctx.input(|input| input.time) + 0.016),
            ..egui::RawInput::default()
        };
        self.now += Duration::from_millis(16);
        let runtime = &mut self.runtime;
        let now = self.now;
        let output = self
            .ctx
            .run_ui(raw, |ui| runtime.ui(ui, &mut NoTextures, now));
        self.ime = output.platform_output.ime.as_ref().map(|ime| ime.rect);
        self.told = output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|update| update.nodes.iter())
            .filter_map(|(_, node)| {
                let label = node.label()?.to_owned();
                let bounds = node.bounds()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                let on = node
                    .toggled()
                    .map(|toggled| toggled == egui::accesskit::Toggled::True);
                Some((label, rect, on))
            })
            .collect();
        output.drop_without_applying_deltas();
    }

    /// `count` frames with nothing new.
    fn settle(&mut self, count: usize) {
        for _ in 0..count {
            self.step(Vec::new());
        }
    }

    /// A touch button or sheet row takes precedence over a duplicate
    /// desktop command or tab. For equal targets prefer the lower row.
    fn find(&self, name: &str) -> Option<&Told> {
        self.told
            .iter()
            .filter(|(label, rect, _)| label == name && rect.area() > 0.0)
            .max_by(|a, b| {
                let target = |r: egui::Rect| r.width() >= 43.5 && r.height() >= 43.5;
                let window = egui::Rect::from_min_size(Pos2::ZERO, self.size);
                window
                    .contains(a.1.center())
                    .cmp(&window.contains(b.1.center()))
                    .then_with(|| target(a.1).cmp(&target(b.1)))
                    .then_with(|| a.1.top().total_cmp(&b.1.top()))
            })
    }

    /// Live labels include the selected brush and diameter. These are
    /// the same controls a screen reader can find in the active band.
    fn paint_key(&self, slot: usize) -> String {
        let anchor = self.rect(&sue_lang::text("paint", "layers-3"));
        let mut keys: Vec<_> = self
            .told
            .iter()
            .filter(|(_, r, on)| {
                on.is_some() && (r.center().y - anchor.center().y).abs() < 1. && r.width() >= 43.5
            })
            .collect();
        keys.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
        assert_eq!(keys.len(), 6, "touch paint row {keys:?}");
        keys[slot].0.clone()
    }

    /// Where `name` is.
    fn rect(&self, name: &str) -> egui::Rect {
        self.find(name)
            .unwrap_or_else(|| {
                let names: Vec<&str> = self.told.iter().map(|told| told.0.as_str()).collect();
                panic!("{name:?} is on screen: {names:?}")
            })
            .1
    }

    /// Whether `name` is on.
    fn on(&self, name: &str) -> Option<bool> {
        self.find(name).and_then(|told| told.2)
    }

    /// A tap of the mouse on `name`.
    fn tap(&mut self, name: &str) {
        let at = self.rect(name).center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.step(vec![egui::Event::PointerMoved(at)]);
        self.step(vec![press(true)]);
        self.step(vec![press(false)]);
        self.settle(20);
    }

    /// A finger (touch `id`) laid down at `from`, moved to `to` and
    /// lifted, as the window hands it over: each touch with the pointer
    /// it moves.
    fn finger(&mut self, id: u64, from: Pos2, to: Pos2) {
        self.step(touch_down(id, from, None));
        for index in 1..=12 {
            let at = from + (to - from) * (index as f32 / 12.0);
            self.step(touch_move(id, at, None));
        }
        // As in egui-winit, retire the emulated pointer at lift. A tap
        // elsewhere must not drag from the previous finger's location.
        let mut release = touch_up(id, to);
        release.push(egui::Event::PointerGone);
        self.step(release);
        self.settle(20);
    }

    fn rice(&self) -> &sue_rice::RiceSchema {
        &self.runtime.engine.world.rice
    }
}

#[test]
fn phone_settings_scale_can_be_recovered_with_a_finger() {
    const KEY: &str = sue_wm::scale::UI_SCALE_KEY;
    let mut d = TouchDriver::new(
        "recover-interface-size",
        "phone",
        "studio",
        vec2(390., 844.),
    );
    for pixels in [vec2(334., 692.), vec2(826., 394.)] {
        d.runtime
            .engine
            .world
            .rice
            .set(KEY, sue_rice::RiceValue::Text("200".into()))
            .unwrap();
        d.size = pixels / 1.8;
        d.settle(8);
        d.runtime.request(
            ShellRequest::OpenSettings(Some("appearance".into())),
            &mut NoTextures,
            d.now,
        );
        d.settle(12);
        assert_eq!(d.ctx.zoom_factor(), 1.8);
        let back = d.rect("All settings");
        let body = egui::Rect::from_min_max(
            pos2(back.left(), back.bottom() + 4.),
            pos2(back.right(), d.size.y - 12.),
        );
        let from = pos2(body.right() - 11., body.bottom() - 8.);
        let to = from - vec2(0., (body.height() * 0.4).min(57.));
        for i in 0..12 {
            if d.find("Interface scale")
                .is_some_and(|(_, r, _)| body.contains(r.center()) && r.height() > 23.)
            {
                break;
            }
            d.finger(i + 1, from, to);
        }
        let picker = d.rect("Interface scale");
        assert!(body.contains(picker.center()), "{picker:?}, {body:?}");
        d.finger(20, picker.center(), picker.center());
        for i in 0..10 {
            if d.find("100%").is_some_and(|(_, r, _)| r.height() > 19.) {
                break;
            }
            let choices = d
                .told
                .iter()
                .filter(|(name, r, _)| name.ends_with('%') && r.height() > 12.);
            let top = choices
                .min_by(|a, b| a.1.top().total_cmp(&b.1.top()))
                .expect("visible percentages");
            let from = top.1.center();
            let dy = if top.0.trim_end_matches('%').parse::<u16>().unwrap_or(0) > 100 {
                42.
            } else {
                -42.
            };
            d.finger(21 + i, from, from + vec2(0., dy));
        }
        let at = d.rect("100%").center();
        d.finger(40, at, at);
        d.size = pixels / 0.9;
        d.settle(8);
        assert_eq!(d.ctx.zoom_factor(), 0.9);
        assert_eq!(d.rice().get_str(KEY), Some("100"));
        // The page can unfold into a sidebar when shrinking the UI.
        // Let the next tap compare another size without another search.
        let again = d.rect("Interface scale");
        assert!(
            again.height() >= 43.5 && again.top() >= 0. && again.bottom() <= d.size.y,
            "{again:?}"
        );
        d.finger(41, again.center(), again.center());
        assert!(d.find("100%").is_some(), "the picker reopens");
        d.runtime.shell.close_window();
        d.settle(6);
    }
}

impl Drop for TouchDriver {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn touch(id: u64, phase: egui::TouchPhase, pos: Pos2, force: Option<f32>) -> egui::Event {
    egui::Event::Touch {
        device_id: egui::TouchDeviceId(1),
        id: egui::TouchId(id),
        phase,
        pos,
        force,
    }
}

fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

fn touch_down(id: u64, at: Pos2, force: Option<f32>) -> Vec<egui::Event> {
    vec![
        touch(id, egui::TouchPhase::Start, at, force),
        egui::Event::PointerMoved(at),
        button(at, true),
    ]
}

fn touch_move(id: u64, at: Pos2, force: Option<f32>) -> Vec<egui::Event> {
    vec![
        touch(id, egui::TouchPhase::Move, at, force),
        egui::Event::PointerMoved(at),
    ]
}

fn touch_up(id: u64, at: Pos2) -> Vec<egui::Event> {
    vec![
        touch(id, egui::TouchPhase::End, at, None),
        button(at, false),
    ]
}

/// The pixels of the picture's top layer.
fn layer_bytes(runtime: &Runtime) -> (Vec<u8>, u32) {
    let arena = &runtime.engine.world.arena;
    let picture = arena
        .iter()
        .find(|(_, entity)| sue_model::picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .unwrap();
    let layer = sue_paint::doc::layers(arena, picture).last().unwrap().id;
    let raster = sue_paint::doc::raster(arena, layer).unwrap();
    (raster.bytes().unwrap().to_vec(), raster.width())
}

/// The leftmost column of pixels that differs between `before` and
/// `after`, rows `width` pixels wide.
fn leftmost_change(before: &[u8], after: &[u8], width: u32) -> Option<u32> {
    before
        .chunks(4)
        .zip(after.chunks(4))
        .enumerate()
        .filter(|(_, (a, b))| a != b)
        .map(|(index, _)| index as u32 % width)
        .min()
}

/// A stroke by touch `id` from `from` to `to` on the desktop driver.
fn stroke(paint: &mut PaintDriver, id: u64, force: Option<f32>, from: Pos2, to: Pos2) {
    paint.step(touch_down(id, from, force));
    for index in 1..=10 {
        let at = from + (to - from) * (index as f32 / 10.0);
        paint.step(touch_move(id, at, force));
    }
    paint.step(touch_up(id, to));
    paint.settle(10);
}

// FG-36 (01:04:28): the finger button, fingers only gesture.
#[test]
fn with_draw_with_fingers_off_a_finger_moves_the_view_and_only_the_pen_draws() {
    let mut paint = PaintDriver::new("touch-finger");
    // Touch 1 is a finger, touch 2 the pen, as the system says.
    sue_platform::stylus::mark_touch_for_test(1, false);
    sue_platform::stylus::mark_touch_for_test(2, true);
    let middle = paint_middle(&paint.runtime);
    let (from, to) = (middle - vec2(80.0, 0.0), middle + vec2(-20.0, 30.0));
    let depth = |paint: &PaintDriver| paint.runtime.engine.history.depth();

    // Fingers draw at first.
    let (blank, width) = layer_bytes(&paint.runtime);
    let start = depth(&paint);
    stroke(&mut paint, 1, None, from, to);
    assert_eq!(depth(&paint), start + 1, "the finger drew a stroke");
    assert_ne!(layer_bytes(&paint.runtime).0, blank);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(4);
    assert_eq!(layer_bytes(&paint.runtime).0, blank);

    // Draw with Fingers off, as its command switches it.
    paint.command("touch.finger_draws");
    paint.settle(2);
    let rice = &paint.runtime.engine.world.rice;
    assert_eq!(
        rice.get_bool(sue_paint::studio_mode::FINGER_KEY),
        Some(false)
    );

    // The pen still draws; where its line lands on the picture is noted.
    let start = depth(&paint);
    stroke(&mut paint, 2, Some(0.6), from, to);
    assert_eq!(depth(&paint), start + 1, "the pen drew");
    let drawn = layer_bytes(&paint.runtime).0;
    let first = leftmost_change(&blank, &drawn, width).expect("the pen left paint");
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(4);

    // An Android finger can report exactly the same force as the pen.
    // It moves the view and adds no undo step.
    let start = depth(&paint);
    stroke(&mut paint, 1, Some(0.6), middle, middle + vec2(120.0, 0.0));
    assert_eq!(depth(&paint), start, "a finger adds nothing to undo");
    assert_eq!(
        layer_bytes(&paint.runtime).0,
        blank,
        "a finger paints nothing"
    );

    // The same pen line lands further left on the picture, which moved
    // right under it.
    stroke(&mut paint, 2, Some(0.6), from, to);
    let again = layer_bytes(&paint.runtime).0;
    let moved = leftmost_change(&blank, &again, width).expect("the pen left paint");
    assert!(
        moved + 40 < first,
        "the view moved with the finger: the line starts at {moved}, before at {first}"
    );
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(4);

    // A finger that lands and lifts without pressing the canvas (as when
    // the window hands over no pointer for it) leaves the mouse its own:
    // a mouse drag after it still draws instead of moving the view.
    paint.step(vec![touch(1, egui::TouchPhase::Start, middle, None)]);
    paint.step(vec![touch(1, egui::TouchPhase::End, middle, None)]);
    paint.settle(4);
    let start = depth(&paint);
    paint.drag(from, to, egui::PointerButton::Primary);
    assert_eq!(depth(&paint), start + 1, "the mouse drew after the finger");
    assert_ne!(layer_bytes(&paint.runtime).0, blank);
    paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
    paint.settle(4);

    // Switched back on, a finger draws again.
    paint.command("touch.finger_draws");
    paint.settle(2);
    let start = depth(&paint);
    stroke(&mut paint, 1, Some(0.6), from, to);
    assert_eq!(depth(&paint), start + 1);
    sue_platform::stylus::forget_for_test();
}

/// The zoom the window title shows, such as `65.3%`.
fn zoom_in_title(paint: &PaintDriver) -> String {
    let title = paint
        .runtime
        .applets
        .get(&AppletId::new(sue_paint::ID).unwrap())
        .and_then(|applet| applet.window_title(&paint.runtime.engine.world.arena))
        .unwrap_or_default();
    title
        .split_whitespace()
        .find(|word| word.ends_with("%)"))
        .unwrap_or_else(|| panic!("a zoom in {title:?}"))
        .to_owned()
}

/// Two fingers land around `middle`, spread apart and lift.
fn pinch(paint: &mut PaintDriver, middle: Pos2) {
    let (one, two) = (middle - vec2(40.0, 0.0), middle + vec2(40.0, 0.0));
    paint.step(touch_down(5, one, None));
    paint.step(vec![touch(6, egui::TouchPhase::Start, two, None)]);
    for spread in 1..=8 {
        let d = vec2(10.0, 0.0) * spread as f32;
        paint.step(vec![
            touch(5, egui::TouchPhase::Move, one - d, None),
            touch(6, egui::TouchPhase::Move, two + d, None),
            egui::Event::PointerMoved(one - d),
        ]);
    }
    paint.step(vec![
        touch(6, egui::TouchPhase::End, two + vec2(80.0, 0.0), None),
        touch(5, egui::TouchPhase::End, one - vec2(80.0, 0.0), None),
        button(one - vec2(80.0, 0.0), false),
    ]);
    paint.settle(10);
}

// 01:04:44: the touch gesture settings, wired.
#[test]
fn the_two_finger_pinch_zooms_only_while_its_setting_allows_it() {
    let mut paint = PaintDriver::new("touch-pinch-setting");
    let middle = paint_middle(&paint.runtime);
    let set = |paint: &mut PaintDriver, value: &str| {
        paint
            .runtime
            .engine
            .world
            .rice
            .set(
                sue_paint::studio_mode::PINCH_KEY,
                sue_rice::RiceValue::Text(value.to_owned()),
            )
            .unwrap();
    };
    let was = zoom_in_title(&paint);
    set(&mut paint, "none");
    pinch(&mut paint, middle);
    assert_eq!(
        zoom_in_title(&paint),
        was,
        "a pinch set to Nothing keeps the zoom"
    );
    set(&mut paint, "scale");
    pinch(&mut paint, middle);
    assert_ne!(zoom_in_title(&paint), was, "a pinch zooms again");
}

/// Two fingers land either side of `middle` and move together by `shift`
/// while turning by `turn` radians about their middle, then lift.
fn two_fingers(paint: &mut PaintDriver, middle: Pos2, shift: egui::Vec2, turn: f32) {
    let arm = vec2(40.0, 0.0);
    paint.step(touch_down(7, middle - arm, None));
    paint.step(vec![touch(8, egui::TouchPhase::Start, middle + arm, None)]);
    let mut at = (middle - arm, middle + arm);
    for step in 1..=8 {
        let part = step as f32 / 8.0;
        let centre = middle + shift * part;
        let arm = egui::emath::Rot2::from_angle(turn * part) * arm;
        at = (centre - arm, centre + arm);
        paint.step(vec![
            touch(7, egui::TouchPhase::Move, at.0, None),
            touch(8, egui::TouchPhase::Move, at.1, None),
            egui::Event::PointerMoved(at.0),
        ]);
    }
    paint.step(vec![
        touch(8, egui::TouchPhase::End, at.1, None),
        touch(7, egui::TouchPhase::End, at.0, None),
        button(at.0, false),
    ]);
    paint.settle(10);
}

// 01:04:44: the two-finger swipe and rotation follow their settings too.
// A mouse line drawn after each gesture lands where the view put the
// picture: in the same place while the gesture is set to Nothing.
#[test]
fn the_two_finger_swipe_and_rotation_move_the_view_only_while_set_to() {
    let mut paint = PaintDriver::new("touch-swipe-rotation-setting");
    let middle = paint_middle(&paint.runtime);
    let (from, to) = (middle - vec2(60.0, 10.0), middle + vec2(30.0, 25.0));
    let set = |paint: &mut PaintDriver, key: &str, value: &str| {
        paint
            .runtime
            .engine
            .world
            .rice
            .set(key, sue_rice::RiceValue::Text(value.to_owned()))
            .unwrap();
    };
    let line = |paint: &mut PaintDriver| {
        paint.drag(from, to, egui::PointerButton::Primary);
        let drawn = layer_bytes(&paint.runtime).0;
        paint.step(vec![key(egui::Key::Z, egui::Modifiers::COMMAND)]);
        paint.settle(4);
        drawn
    };
    paint.command("view.reset_display");
    paint.settle(4);
    let still = line(&mut paint);
    // The same line: the brush samples the clock, so a line drawn later
    // may round a few edge pixels one step the other way.
    let same = |drawn: &[u8]| {
        drawn.len() == still.len()
            && drawn.iter().zip(&still).all(|(a, b)| a.abs_diff(*b) <= 1)
            && drawn.iter().zip(&still).filter(|(a, b)| a != b).count() < 16
    };
    let gestures = [
        (
            sue_paint::studio_mode::SWIPE_KEY,
            "move",
            vec2(90.0, 0.0),
            0.0,
        ),
        (
            sue_paint::studio_mode::ROTATE_KEY,
            "rotate",
            vec2(0.0, 0.0),
            0.6,
        ),
    ];
    for (setting, on, shift, turn) in gestures {
        set(&mut paint, setting, "none");
        two_fingers(&mut paint, middle, shift, turn);
        assert!(same(&line(&mut paint)), "{setting} set to Nothing");
        set(&mut paint, setting, on);
        two_fingers(&mut paint, middle, shift, turn);
        assert!(!same(&line(&mut paint)), "{setting} moved the view");
        // Back to where the picture was, for the next gesture.
        paint.command("view.reset_display");
        paint.settle(4);
        assert!(same(&line(&mut paint)), "{setting}: the view reset");
    }
}

// FG-36 (01:04:50): the edge key bar from either side; once docked,
// twice pinned.
#[test]
fn the_edge_key_bar_swipes_in_then_pins_from_either_side() {
    let mut tablet = TouchDriver::new("touch-key-bar", "tablet", "studio", vec2(1180.0, 820.0));
    let pin = sue_lang::text("paint", "edge-key-bar-pin");
    let hide = sue_lang::text("paint", "edge-key-bar-hide");
    let ctrl = sue_lang::text("paint", "studio-key-ctrl");
    let tab = tablet.rect(&sue_lang::text("paint", "edge-key-bar"));
    assert!(tablet.find("Esc").is_none(), "the bar starts away");
    // The keyboard sits at the right of the Studio header. Swipe
    // from just inside that edge, halfway down the workspace.
    let edge = tab.right() - 4.0;
    let y = tablet.size.y * 0.5;
    tablet.finger(1, pos2(edge, y), pos2(edge - 90.0, y));
    assert!(tablet.find("Esc").is_some(), "one swipe brings the bar in");
    assert_eq!(tablet.on(&pin), Some(false), "open, not pinned");
    let peek = tablet.rect("Esc");
    assert!(peek.center().x > tablet.size.x / 2.0, "on the right");
    // The very first swipe has already made room for the keys.
    let view = tablet
        .ctx
        .read_response(egui::Id::unique("sue-paint-canvas"))
        .unwrap()
        .rect;
    assert!(peek.left() >= view.right());
    // A second swipe from that same edge pins the keys.
    tablet.finger(2, pos2(edge, y), pos2(edge - 90.0, y));
    assert_eq!(tablet.on(&pin), Some(true), "two swipes pin it");
    // A latched key.
    tablet.tap(&ctrl);
    assert_eq!(tablet.on(&ctrl), Some(true), "Ctrl stays down");
    tablet.tap(&ctrl);
    assert_eq!(tablet.on(&ctrl), Some(false));
    // A swipe from the left edge takes it there.
    let left = 8.0;
    tablet.finger(3, pos2(left, y), pos2(left + 100.0, y));
    assert!(
        tablet.rect("Esc").center().x < tablet.size.x / 2.0,
        "the bar moved to the left: {:?}",
        tablet.rect("Esc")
    );
    // Put away, the keyboard button brings it back.
    tablet.tap(&hide);
    assert!(tablet.find("Esc").is_none(), "put away");
    tablet.tap(&sue_lang::text("paint", "edge-key-bar"));
    assert_eq!(tablet.on(&pin), Some(false), "back, still temporary");
    // Its last button opens Settings, where T1 to T7 are chosen.
    tablet.tap(&sue_lang::text("paint", "edge-key-bar-choose"));
    assert!(
        tablet.runtime.shell.window_rect().is_some(),
        "Settings is open"
    );
}

/// How many layers the open picture has.
fn layer_count(runtime: &Runtime) -> usize {
    let arena = &runtime.engine.world.arena;
    let picture = arena
        .iter()
        .find(|(_, entity)| sue_model::picture::is_picture(entity))
        .map(|(_, entity)| entity.id())
        .unwrap();
    sue_paint::doc::layers(arena, picture).len()
}

// FG-36 (01:05:29): T1 to T7 run the commands chosen for them.
#[test]
fn a_t_key_runs_the_command_chosen_for_it_and_undo_takes_it_back() {
    let mut tablet = TouchDriver::new("touch-t-keys", "tablet", "studio", vec2(1180.0, 820.0));
    tablet
        .runtime
        .engine
        .world
        .rice
        .set(
            &sue_paint::studio_mode::custom_key(0),
            sue_rice::RiceValue::Text("layer.new".to_owned()),
        )
        .unwrap();
    tablet.tap(&sue_lang::text("paint", "edge-key-bar"));
    tablet.tap(&sue_lang::text("paint", "edge-key-bar-pin"));
    let before = layer_count(&tablet.runtime);
    tablet.tap("T1");
    assert_eq!(
        layer_count(&tablet.runtime),
        before + 1,
        "T1 made a new layer"
    );
    tablet.tap(&sue_lang::text("paint", "undo"));
    assert_eq!(layer_count(&tablet.runtime), before, "Undo took it back");
    tablet.tap(&sue_lang::text("paint", "redo"));
    assert_eq!(
        layer_count(&tablet.runtime),
        before + 1,
        "Redo made it again"
    );
}

// FG-36 (01:04:28, 01:06:57): the finger button and the timelapse on
// Studio Mode's command bar.
#[test]
fn studio_modes_command_bar_switches_draw_with_fingers_and_the_timelapse() {
    let mut tablet = TouchDriver::new("touch-command-bar", "tablet", "studio", vec2(1180.0, 820.0));
    let fingers = sue_lang::text("paint", "draw-with-fingers");
    let record = sue_lang::text("paint", "record-timelapse-2");
    assert_eq!(tablet.on(&fingers), Some(true));
    tablet.tap(&fingers);
    assert_eq!(tablet.on(&fingers), Some(false));
    assert_eq!(
        tablet.rice().get_bool(sue_paint::studio_mode::FINGER_KEY),
        Some(false)
    );
    assert_eq!(tablet.on(&record), Some(false));
    tablet.tap(&record);
    assert_eq!(tablet.on(&record), Some(true), "recording");
    // Undo is on the bar beside them.
    assert!(tablet.find(&sue_lang::text("paint", "undo")).is_some());
}

/// The choice is in the menu one sees, not only a command.
#[test]
fn the_window_menu_goes_into_the_phone_layout_and_back() {
    let mut desk = TouchDriver::new("touch-menu", "auto", "simple", vec2(1440.0, 900.0));
    let text = |key: &str| sue_lang::text("paint", key);
    let form = |desk: &TouchDriver| desk.runtime.shell.form_factor();
    assert_eq!(form(&desk), sue_platform::FormFactor::Desktop);
    for name in ["window", "interface", "phone"] {
        desk.tap(&text(name));
        desk.settle(6);
    }
    desk.settle(10);
    assert_eq!(form(&desk), sue_platform::FormFactor::Mobile);
    assert!(desk.find(&text("simple-more")).is_some(), "in Simple Mode");
}

/// A computer shows the phone layout for a recording, and Simple Mode,
/// which has no Window menu, leads back out of it.
#[test]
fn simple_mode_on_a_computer_leads_back_to_its_own_layout() {
    let mut phone = TouchDriver::new("touch-leave", "phone", "simple", vec2(709.0, 1260.0));
    let leave = sue_lang::text("paint", "simple-leave-layout");
    let more = sue_lang::text("paint", "simple-more");
    phone.tap(&more);
    phone.tap(&leave);
    phone.settle(10);
    assert_eq!(phone.rice().get_str("display.interface"), Some("auto"));
    let form = phone.runtime.shell.form_factor();
    assert_eq!(form, sue_platform::FormFactor::Desktop);
    assert!(phone.find(&more).is_none(), "the desktop's own layout");
}

// 01:02:49: the phone's compact interface.
#[test]
fn on_a_phone_simple_mode_keeps_its_bar_and_the_more_sheet_switches_fingers() {
    let mut phone = TouchDriver::new("touch-phone", "phone", "simple", vec2(430.0, 932.0));
    for name in [
        "undo",
        "redo",
        "draw-with-fingers",
        "simple-more",
        "start-back",
    ] {
        let rect = phone.rect(&sue_lang::text("paint", name));
        assert!(rect.width() >= 40.0, "{name} is thumb sized: {rect:?}");
    }
    for name in ["eraser", "color-2", "layers-3"] {
        assert!(
            phone.find(&sue_lang::text("paint", name)).is_some(),
            "{name}"
        );
    }
    for i in 0..6 {
        let name = phone.paint_key(i);
        let rect = phone.rect(&name);
        assert!(
            rect.width() >= 50. && rect.height() >= 56.,
            "{name}: {rect:?}"
        );
    }
    let tool = phone.paint_key(0);
    phone.tap(&sue_lang::text("paint", "eraser"));
    assert_eq!(phone.on(&sue_lang::text("paint", "eraser")), Some(true));
    phone.tap(&phone.paint_key(0));
    assert_eq!(phone.paint_key(0), tool);
    phone.tap(&sue_lang::text("paint", "simple-more"));
    let studio = sue_lang::text("paint", "simple-to-studio");
    assert!(phone.find(&studio).is_some(), "the More sheet is open");
    // The sheet's own Draw with Fingers row (lower than the bar's button).
    phone.tap(&sue_lang::text("paint", "draw-with-fingers"));
    assert_eq!(
        phone.rice().get_bool(sue_paint::studio_mode::FINGER_KEY),
        Some(false)
    );
    phone.settle(30);
    assert!(phone.find(&studio).is_none(), "the sheet closed");
    // Switching to Studio Mode from the sheet.
    phone.tap(&sue_lang::text("paint", "simple-more"));
    phone.tap(&studio);
    assert_eq!(
        phone.rice().get_str(sue_paint::simple::MODE_KEY),
        Some("studio")
    );
}
