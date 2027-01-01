//! `SUE_SNAPSHOT_ONLY=endless`: a small world on an endless canvas, seen
//! at four depths, each 32 times as close as the one before: a house on a
//! hill, the flower in its window, the ladybug on the flower and the
//! night in one of its spots. Then lines drawn with the pen down there,
//! all of it again by Fit, the question of the export, the New dialog,
//! Sue START, and the same canvas on a tablet and on a phone.
//! `SUE_SNAPSHOT_ONLY=endless-brushes`: one painted on with many brushes,
//! then a part of it from four and from 32 times as close.

use std::collections::HashMap;
use std::f64::consts::{PI, TAU};

use egui::{Event, Pos2, vec2};
use sue_paint::endless::{CELL, Cell, Kind, Knot, Line, store};
use sue_rice::RiceValue;
use sue_wm::ArenaEdit;

use super::super::Tour;
use super::crisp::{rest, stroke};
use super::p6_tools_b::click_text;

/// How many levels lie between two of the sheets.
const LEVELS: u32 = 5;

type At = [f64; 2];
type Rgb = [f32; 3];

/// Where a scene is drawn: about 1000 units around a middle.
#[derive(Clone)]
struct Sheet {
    cell: Cell,
    middle: At,
}

impl Sheet {
    /// The sheet [`LEVELS`] further in whose middle is at `at` here.
    fn deeper(&self, at: At) -> Self {
        let times = 2.0_f64.powi(LEVELS as i32);
        let there = [0, 1].map(|axis| (self.middle[axis] + at[axis]) * times);
        let by = there.map(|v| (v / CELL).floor());
        Self {
            cell: self.cell.below(LEVELS).beside(by.map(|v| v as i64)),
            middle: [0, 1].map(|axis| there[axis] - by[axis] * CELL),
        }
    }
}

/// The lines so far, by the cells they go to.
#[derive(Default)]
struct World {
    order: i64,
    lines: HashMap<Cell, Vec<Line>>,
}

/// A path: straight ways and curves.
struct Path(Vec<Knot>);

impl Path {
    fn from(at: At) -> Self {
        Self(vec![Knot::new(at, 0.0)])
    }

    fn to(self, at: At) -> Self {
        let last = self.0[self.0.len() - 1].at;
        let half = [0, 1].map(|axis| (last[axis] + at[axis]) * 0.5);
        self.curve(half, at)
    }

    /// Bends towards `by` on the way to `at`.
    fn curve(mut self, by: At, at: At) -> Self {
        self.0.push(Knot::new(by, 0.0));
        self.0.push(Knot::new(at, 0.0));
        self
    }

    /// An ellipse around `at`, turned by `turn`.
    fn round(at: At, wide: f64, high: f64, turn: f64) -> Self {
        const ARCS: usize = 16;
        let point = |angle: f64, far: f64| {
            let [x, y] = [angle.cos() * wide * far, angle.sin() * high * far];
            let (sin, cos) = turn.sin_cos();
            [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos]
        };
        let step = TAU / ARCS as f64;
        (1..=ARCS).fold(Self::from(point(0.0, 1.0)), |path, index| {
            let angle = index as f64 * step;
            path.curve(
                point(angle - step * 0.5, 1.0 / (step * 0.5).cos()),
                point(angle, 1.0),
            )
        })
    }
}

impl World {
    fn lay(&mut self, sheet: &Sheet, kind: Kind, color: Rgb, opacity: f32, path: Path) {
        self.order += 1;
        let knots = path.0.into_iter().map(|mut knot| {
            knot.at = [0, 1].map(|axis| knot.at[axis] + sheet.middle[axis]);
            knot
        });
        let line = Line {
            order: self.order,
            part: 0,
            kind,
            color,
            opacity,
            hardness: 1.0,
            brushed: None,
            knots: knots.collect(),
        };
        self.lines.entry(sheet.cell.clone()).or_default().push(line);
    }

    fn fill(&mut self, sheet: &Sheet, color: Rgb, path: Path) {
        self.lay(sheet, Kind::Shape, color, 1.0, path);
    }

    /// A line `from` to `to` half as wide as said at its two ends.
    fn ink(&mut self, sheet: &Sheet, color: Rgb, [from, to]: [f64; 2], mut path: Path) {
        let last = (path.0.len() - 1) as f64;
        for (index, knot) in path.0.iter_mut().enumerate() {
            knot.radius = from + (to - from) * index as f64 / last;
        }
        self.lay(sheet, Kind::Ink, color, 1.0, path);
    }

    fn rect(&mut self, sheet: &Sheet, color: Rgb, [x0, y0, x1, y1]: [f64; 4]) {
        let path = Path::from([x0, y0]).to([x1, y0]).to([x1, y1]);
        self.fill(sheet, color, path.to([x0, y1]).to([x0, y0]));
    }

    fn disc(&mut self, sheet: &Sheet, color: Rgb, at: At, radius: f64) {
        self.fill(sheet, color, Path::round(at, radius, radius, 0.0));
    }

    /// A hill whose crest goes through `crest`, down to below.
    fn hill(&mut self, sheet: &Sheet, color: Rgb, crest: &[[f64; 4]]) {
        let mut path = Path::from([-2400.0, 1600.0]).to([-2400.0, crest[0][1]]);
        for [bx, by, x, y] in crest {
            path = path.curve([*bx, *by], [*x, *y]);
        }
        self.fill(
            sheet,
            color,
            path.to([2400.0, 1600.0]).to([-2400.0, 1600.0]),
        );
    }

    /// A house with its window's middle at `at`, `scale` large.
    fn house(
        &mut self,
        sheet: &Sheet,
        [x, y]: At,
        scale: f64,
        [wall, roof, wood, light]: [Rgb; 4],
    ) {
        let at = |dx: f64, dy: f64| [x + dx * scale, y + dy * scale];
        let area = |a: At, b: At| [a[0], a[1], b[0], b[1]];
        self.rect(sheet, roof, area(at(-118.0, -112.0), at(-94.0, -50.0)));
        self.rect(sheet, wall, area(at(-150.0, -52.0), at(62.0, 92.0)));
        let gable = Path::from(at(-172.0, -48.0)).to(at(-44.0, -134.0));
        self.fill(sheet, roof, gable.to(at(84.0, -48.0)).to(at(-172.0, -48.0)));
        self.rect(sheet, wood, area(at(-118.0, 4.0), at(-68.0, 92.0)));
        self.disc(sheet, light, at(-78.0, 52.0), 3.0 * scale);
        self.rect(sheet, wood, area(at(-27.0, -27.0), at(27.0, 27.0)));
        self.rect(sheet, light, area(at(-22.0, -22.0), at(22.0, 22.0)));
    }
}

const PAPER: Rgb = [0.98, 0.95, 0.88];
const LIGHT: Rgb = [0.99, 0.88, 0.62];
const WOOD: Rgb = [0.47, 0.31, 0.22];
const BRICK: Rgb = [0.80, 0.42, 0.32];

/// The day: a house on a hill. The middle of its window is the middle.
fn day(world: &mut World, sheet: &Sheet) {
    world.rect(
        sheet,
        [0.77, 0.89, 0.93],
        [-2400.0, -1600.0, 2400.0, 1600.0],
    );
    world.disc(sheet, [0.99, 0.82, 0.42], [300.0, -190.0], 46.0);
    for (x, y, size) in [
        (-330.0, -196.0, 1.0),
        (120.0, -246.0, 0.7),
        (430.0, -92.0, 0.6),
    ] {
        for (dx, dy, r) in [(-46.0, 6.0, 22.0), (-14.0, -10.0, 32.0), (26.0, 2.0, 26.0)] {
            world.disc(sheet, [1.0; 3], [x + dx * size, y + dy * size], r * size);
        }
        let low = [x - 46.0 * size, y, x + 26.0 * size, y + 28.0 * size];
        world.rect(sheet, [1.0; 3], low);
    }
    let far = [[-500.0, -40.0, -160.0, 40.0], [300.0, 150.0, 460.0, -20.0]];
    let far = [far[0], far[1], [900.0, -200.0, 2400.0, 60.0]];
    world.hill(sheet, [0.63, 0.79, 0.72], &far);
    let near = [[-700.0, 60.0, -300.0, 96.0], [0.0, 60.0, 260.0, 120.0]];
    let near = [near[0], near[1], [700.0, 220.0, 2400.0, 90.0]];
    world.hill(sheet, [0.45, 0.67, 0.49], &near);
    world.house(sheet, [0.0, 0.0], 1.0, [PAPER, BRICK, WOOD, LIGHT]);
    // The way to the door.
    let way = Path::from([-93.0, 92.0]).curve([-90.0, 170.0], [-10.0, 210.0]);
    let way = way.curve([110.0, 260.0], [40.0, 420.0]);
    world.ink(sheet, [0.91, 0.83, 0.66], [22.0, 80.0], way);
    let trees = [
        (-330.0, 96.0, 1.0),
        (-392.0, 104.0, 0.74),
        (210.0, 112.0, 1.15),
        (350.0, 128.0, 0.8),
    ];
    for (x, y, size) in trees {
        let trunk = Path::from([x, y + 26.0 * size]).to([x, y - 60.0 * size]);
        world.ink(sheet, WOOD, [7.0 * size, 4.0 * size], trunk);
        for (dx, dy, r) in [
            (-22.0, -70.0, 32.0),
            (24.0, -74.0, 30.0),
            (0.0, -104.0, 34.0),
        ] {
            let at = [x + dx * size, y + dy * size];
            world.disc(sheet, [0.27, 0.51, 0.37], at, r * size);
        }
    }
    for index in 0..90 {
        let turn = f64::from(index) * 2.399;
        let x = turn.sin() * 500.0;
        // Not on the way.
        if (-90.0..170.0).contains(&x) {
            continue;
        }
        let y = 190.0 + (f64::from(index) * 0.731).fract() * 130.0;
        let blade = Path::from([x, y]).curve([x + 1.0, y - 9.0], [x + 5.0 * turn.cos(), y - 15.0]);
        world.ink(sheet, [0.33, 0.56, 0.38], [2.4, 0.4], blade);
    }
}

/// The flower in the window.
fn flower(world: &mut World, sheet: &Sheet) {
    const GREEN: Rgb = [0.36, 0.58, 0.38];
    // The bars of the window are behind it, a curtain at its side.
    world.rect(sheet, [0.97, 0.82, 0.55], [-9.0, -704.0, 9.0, 704.0]);
    world.rect(sheet, [0.97, 0.82, 0.55], [-704.0, -200.0, 704.0, -182.0]);
    for side in [-1.0, 1.0] {
        let edge = Path::from([side * 704.0, -704.0]).to([side * 330.0, -704.0]);
        let edge = edge.curve([side * 350.0, 0.0], [side * 470.0, 236.0]);
        world.fill(sheet, [0.85, 0.52, 0.47], edge.to([side * 704.0, 236.0]));
        for fold in [0.25, 0.5, 0.75] {
            let x = 340.0 + 364.0 * fold;
            let fold = Path::from([side * x, -704.0]);
            let fold = fold.curve([side * x, 0.0], [side * (x + 40.0), 230.0]);
            world.ink(sheet, [0.74, 0.41, 0.38], [2.0, 5.0], fold);
        }
    }
    world.rect(sheet, WOOD, [-704.0, 236.0, 704.0, 704.0]);
    world.rect(sheet, [0.60, 0.42, 0.30], [-704.0, 236.0, 704.0, 254.0]);
    let stem = Path::from([0.0, 150.0]).curve([-26.0, 60.0], [0.0, -30.0]);
    world.ink(sheet, GREEN, [9.0, 6.0], stem);
    for (side, y) in [(-1.0, 92.0), (1.0, 60.0)] {
        let leaf = Path::from([-8.0, y]).curve([side * 60.0, y - 80.0], [side * 134.0, y - 52.0]);
        world.fill(sheet, GREEN, leaf.curve([side * 80.0, y + 24.0], [-8.0, y]));
    }
    let pot = Path::from([-84.0, 128.0])
        .to([84.0, 128.0])
        .to([58.0, 240.0]);
    world.fill(sheet, BRICK, pot.to([-58.0, 240.0]).to([-84.0, 128.0]));
    world.rect(sheet, [0.70, 0.35, 0.27], [-94.0, 112.0, 94.0, 142.0]);
    for petal in 0..11 {
        let turn = f64::from(petal) / 11.0 * TAU;
        let at = [turn.cos() * 78.0, turn.sin() * 78.0 - 90.0];
        world.fill(sheet, [1.0, 0.99, 0.97], Path::round(at, 48.0, 21.0, turn));
        let vein = Path::from([turn.cos() * 40.0, turn.sin() * 40.0 - 90.0]);
        let vein = vein.to([turn.cos() * 100.0, turn.sin() * 100.0 - 90.0]);
        world.ink(sheet, [0.90, 0.87, 0.84], [1.4, 0.5], vein);
    }
    world.disc(sheet, [0.96, 0.72, 0.25], [0.0, -90.0], 42.0);
}

/// The ladybug on the heart of the flower. One of its spots is at
/// [`SPOT`].
fn ladybug(world: &mut World, sheet: &Sheet) {
    const DARK: Rgb = [0.10, 0.11, 0.19];
    for index in 1..420 {
        let turn = f64::from(index) * 2.399_963;
        let far = f64::from(index).sqrt() * 62.0;
        let color = [0.88, 0.58 + 0.06 * (turn.sin() as f32), 0.16];
        world.disc(sheet, color, [turn.cos() * far, turn.sin() * far], 17.0);
    }
    for (side, [x, y]) in [-1.0, 1.0]
        .into_iter()
        .flat_map(|side| [[-104.0, 0.0], [10.0, 0.0], [118.0, 0.0]].map(|at| (side, at)))
    {
        let leg = Path::from([x, y + side * 110.0])
            .curve([x - 6.0, side * 190.0], [x + 34.0, side * 236.0]);
        world.ink(sheet, DARK, [13.0, 6.0], leg);
    }
    for side in [-1.0, 1.0] {
        let feeler = Path::from([-196.0, side * 26.0]);
        let feeler = feeler.curve([-250.0, side * 36.0], [-276.0, side * 84.0]);
        world.ink(sheet, DARK, [7.0, 4.0], feeler);
    }
    world.disc(sheet, DARK, [-168.0, 0.0], 74.0);
    world.fill(
        sheet,
        [0.84, 0.24, 0.20],
        Path::round([20.0, 0.0], 200.0, 156.0, 0.0),
    );
    let back = Path::from([-180.0, 0.0]).to([220.0, 0.0]);
    world.ink(sheet, DARK, [6.0, 3.0], back);
    for [x, y] in [
        [-70.0, -76.0],
        [-70.0, 76.0],
        SPOT,
        [40.0, 84.0],
        [142.0, -52.0],
        [142.0, 52.0],
    ] {
        world.disc(sheet, DARK, [x, y], 36.0);
    }
    let shine = Path::from([-104.0, -112.0]).curve([-30.0, -146.0], [60.0, -136.0]);
    world.lay(sheet, Kind::Ink, [1.0; 3], 0.35, {
        let mut shine = shine;
        shine.0.iter_mut().for_each(|knot| knot.radius = 8.0);
        shine
    });
}

const SPOT: At = [40.0, -84.0];

/// The night in the spot.
fn night(world: &mut World, sheet: &Sheet) {
    world.disc(sheet, [0.13, 0.15, 0.29], [0.0, 0.0], 1120.0);
    for index in 0..260 {
        let turn = f64::from(index) * 2.399_963;
        let far = f64::from(index).sqrt() * 62.0;
        let size = 1.2 + (f64::from(index) * 0.618).fract().powi(4) * 3.6;
        let at = [turn.cos() * far, turn.sin() * far - 60.0];
        world.disc(sheet, [0.96, 0.95, 0.86], at, size);
    }
    world.disc(sheet, [0.98, 0.94, 0.78], [-290.0, -170.0], 58.0);
    world.disc(sheet, [0.13, 0.15, 0.29], [-264.0, -184.0], 50.0);
    let bow = |sheet: &Sheet, world: &mut World, color: Rgb, top: f64, left: f64| {
        // Down to the edge of the spot, not over it.
        let (from, to) = (1100.0 * (0.92 * PI).cos(), 1100.0 * (0.08 * PI).cos());
        let path = Path::from([from, 270.0]).curve([left, top], [left + 420.0, top + 90.0]);
        let path = path.curve([to * 0.6, top + 170.0], [to, 270.0]);
        let path = path.curve([to * 0.8, 900.0], [0.0, 1080.0]);
        world.fill(sheet, color, path.curve([from * 0.8, 900.0], [from, 270.0]));
    };
    bow(sheet, world, [0.20, 0.25, 0.41], -40.0, -300.0);
    bow(sheet, world, [0.16, 0.20, 0.33], 70.0, 60.0);
    let colors = [
        [0.33, 0.33, 0.47],
        [0.22, 0.20, 0.33],
        [0.15, 0.14, 0.24],
        LIGHT,
    ];
    world.house(sheet, [70.0, 86.0], 0.8, colors);
    for (x, y, size) in [
        (-150.0, 170.0, 1.0),
        (-206.0, 180.0, 0.7),
        (250.0, 178.0, 0.9),
    ] {
        for (low, wide) in [(0.0, 44.0), (-40.0, 36.0), (-78.0, 26.0)] {
            let tip = [x, y + (low - 74.0) * size];
            let left = [x - wide * size, y + low * size];
            let fir = Path::from(tip)
                .to([x + wide * size, y + low * size])
                .to(left);
            world.fill(sheet, [0.11, 0.16, 0.25], fir.to(tip));
        }
    }
}

/// Makes the canvas and all that is on it.
fn build(tour: &mut Tour<'_>) -> Result<(), String> {
    // The middle of the screen when a new endless canvas opens at 100 %.
    let first = Sheet {
        cell: Cell::new(0, 0, 0),
        middle: [CELL / 3.0; 2],
    };
    let second = first.deeper([0.0, 0.0]);
    let third = second.deeper([0.0, -90.0]);
    let fourth = third.deeper(SPOT);
    let mut world = World::default();
    day(&mut world, &first);
    flower(&mut world, &second);
    ladybug(&mut world, &third);
    night(&mut world, &fourth);
    let (edit, picture) = store::create("A Small World", sue_core::Color::srgb8(255, 255, 255))?;
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let failed = |error: sue_core::TxnError| error.to_string();
            cx.apply(ArenaEdit(edit)).map_err(failed)?;
            let layer = sue_model::picture::layers(cx.arena(), picture)
                .into_iter()
                .find(|layer| store::takes_lines(cx.arena(), *layer))
                .ok_or_else(|| "no layer to draw on".to_owned())?;
            let mut edit = sue_paint::doc::Edit::new("A Small World");
            for (cell, lines) in world.lines {
                edit = store::add(edit, layer, None, &cell, &lines).0;
            }
            cx.apply(ArenaEdit(edit)).map_err(failed)
        })?;
    Ok(())
}

/// Goes [`LEVELS`] further in, so that what is at `at` from the middle of
/// the screen is in the middle then.
fn into(tour: &mut Tour<'_>, middle: Pos2, at: At) {
    let times = 2.0_f64.powi(LEVELS as i32);
    let by = at.map(|v| (v * times / (times - 1.0)) as f32);
    let pointer = middle + vec2(by[0], by[1]);
    tour.camera.input.push(vec![Event::PointerMoved(pointer)]);
    for _ in 0..LEVELS {
        tour.camera.input.push(vec![Event::Zoom(2.0)]);
    }
    rest(tour);
}

/// A line of smoke that goes up from `from`.
fn smoke(tour: &mut Tour<'_>, from: Pos2, index: f32) {
    let points = (0..=70).map(|step| {
        let t = step as f32 / 70.0;
        let side = (t * 9.0 + index * 0.8).sin() * (6.0 + 26.0 * t);
        let right = (index - 1.0) * 7.0 + t * (40.0 + index * 22.0);
        from + vec2(right + side, -t * (150.0 + index * 24.0))
    });
    stroke(tour, points.collect());
}

/// Keeps the view under `name` in Places.
fn keep(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    tour.paint_command("view.places");
    rest(tour);
    click_text(tour, "Place 1")?;
    tour.camera.input.push(vec![Event::Text(name.to_owned())]);
    rest(tour);
    click_text(tour, "Keep This View")?;
    tour.paint_go(&["dialog/close"]);
    rest(tour);
    Ok(())
}

/// A tree with the Object tool round it, and being turned by its handle.
fn pick(tour: &mut Tour<'_>, middle: Pos2) -> Result<(), String> {
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    tour.paint_command("subtool.operation.Object");
    let tree = middle + vec2(188.0, 46.0);
    let round = (0..=48).map(|step| {
        let (sin, cos) = (step as f32 / 48.0 * std::f32::consts::TAU).sin_cos();
        tree + vec2(cos * 76.0, sin * 112.0)
    });
    let round: Vec<Pos2> = round.collect();
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(round[0])]);
    input.push(vec![button(round[0], true)]);
    input.extend(round[1..36].iter().map(|at| vec![Event::PointerMoved(*at)]));
    rest(tour);
    tour.shoot("endless-13-loop")?;
    let input = &mut tour.camera.input;
    input.extend(round[36..].iter().map(|at| vec![Event::PointerMoved(*at)]));
    input.push(vec![button(round[48], false)]);
    rest(tour);
    tour.shoot("endless-14-picked")?;
    let handle = sue_paint::shown_buttons(&tour.camera.ctx)
        .into_iter()
        .find(|(name, _)| name == "mark.endless.stalk")
        .map(|(_, area)| area.center())
        .ok_or("nothing is picked")?;
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(handle)]);
    input.push(vec![button(handle, true)]);
    let to = |step: f32| handle + vec2(4.0, 1.2) * step;
    input.extend((1..=12).map(|step| vec![Event::PointerMoved(to(step as f32))]));
    rest(tour);
    tour.shoot("endless-15-turned")?;
    let escape = |pressed| Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let input = &mut tour.camera.input;
    input.extend([vec![escape(true)], vec![escape(false)]]);
    input.push(vec![button(to(12.0), false)]);
    rest(tour);
    tour.paint_command("select.none");
    tour.paint_command("subtool.pen.G-pen");
    rest(tour);
    Ok(())
}

/// Types `to` into the hex code under the color wheel, which shows `from`.
fn hex(tour: &mut Tour<'_>, from: &str, to: &str) -> Result<(), String> {
    let key = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    click_text(tour, from)?;
    let input = &mut tour.camera.input;
    input.push(vec![key(egui::Key::A, egui::Modifiers::COMMAND)]);
    input.push(vec![Event::Text(to.to_owned())]);
    input.push(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    rest(tour);
    Ok(())
}

/// A canvas with a stroke of each of many brushes, and two looks at the
/// paint from close by.
pub(super) fn brushes(tour: &mut Tour<'_>) -> Result<(), String> {
    const STROKES: [(&str, &str); 18] = [
        ("pencil.Pencil", "#3a3a44"),
        ("pencil.Charcoal", "#22222a"),
        ("pencil.Chalk", "#3f7f6a"),
        ("pencil.Crayon", "#c8503c"),
        ("pencil.Pastel", "#d98a4a"),
        ("pen.Calligraphy", "#26324f"),
        ("brush.Gouache", "#2f6f9f"),
        ("brush.Round_watercolor_brush", "#3c8fc0"),
        ("brush.Wet_wash", "#b0577f"),
        ("brush.Oil_paint", "#8a5a2c"),
        ("brush.Dry_ink", "#1e1e24"),
        ("brush.Pointillism", "#d0603a"),
        ("airbrush.Spray", "#5a6fb0"),
        ("decoration.Leaves", "#4f7f3a"),
        ("decoration.Flowers", "#c0507a"),
        ("decoration.Brick_wall", "#7f4a3a"),
        ("decoration.Rope", "#6b5230"),
        ("decoration.Stars", "#c09a30"),
    ];
    super::open_paint(tour);
    tour.settle();
    let (edit, _) = store::create("Every Brush", sue_core::Color::srgb8(255, 255, 255))?;
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            cx.apply(ArenaEdit(edit)).map_err(|error| error.to_string())
        })?;
    rest(tour);
    tour.paint_command("view.actual");
    rest(tour);
    let paint = tour.paint.clone();
    let room = tour.runtime.applets.get(&paint);
    let room = room.and_then(|applet| applet.notice_room());
    let middle = room.ok_or("no canvas")?.center();
    let mut shown = "#000000".to_owned();
    for (index, (brush, color)) in STROKES.iter().enumerate() {
        tour.paint_command(&format!("subtool.{brush}"));
        hex(tour, &shown, color)?;
        shown = (*color).to_owned();
        let place = vec2((index % 3) as f32 - 1.0, (index / 3) as f32 - 2.5);
        let at = middle + place * vec2(262.0, 122.0);
        let points = (0..=60).map(|step| {
            let t = step as f32 / 60.0 * 2.0 - 1.0;
            at + vec2(t * 100.0, (t * 4.6).sin() * 30.0)
        });
        stroke(tour, points.collect());
    }
    tour.paint_command("subtool.pen.G-pen");
    tour.shoot("endless-brushes-1")?;
    // Around the crayon.
    let crayon = middle + vec2(-262.0, -1.5 * 122.0);
    for (name, levels) in [("endless-brushes-2", 2), ("endless-brushes-3", 3)] {
        let input = &mut tour.camera.input;
        input.push(vec![Event::PointerMoved(crayon)]);
        for _ in 0..levels {
            input.push(vec![Event::Zoom(2.0)]);
        }
        rest(tour);
        tour.shoot(name)?;
    }
    Ok(())
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    super::open_paint(tour);
    tour.settle();
    build(tour)?;
    rest(tour);
    tour.paint_command("view.actual");
    rest(tour);
    let paint = tour.paint.clone();
    let room = tour.runtime.applets.get(&paint);
    let room = room.and_then(|applet| applet.notice_room());
    let middle = room.ok_or("no canvas")?.center();
    tour.shoot("endless-1-house")?;
    pick(tour, middle)?;
    keep(tour, "The house")?;
    into(tour, middle, [0.0, 0.0]);
    tour.shoot("endless-2-window")?;
    keep(tour, "Its window")?;
    into(tour, middle, [0.0, -90.0]);
    tour.shoot("endless-3-flower")?;
    keep(tour, "Ladybug")?;
    into(tour, middle, SPOT);
    tour.shoot("endless-4-spot")?;
    keep(tour, "Night in a spot")?;
    // Smoke out of the chimney with the pen, there, in the sub color.
    tour.paint_command("subtool.pen.G-pen");
    tour.paint_command("color.swap");
    for index in 0..3 {
        smoke(tour, middle + vec2(-15.0, -10.0), index as f32);
    }
    tour.shoot("endless-5-drawn")?;
    tour.paint_command("view.fit");
    rest(tour);
    tour.shoot("endless-6-all")?;
    tour.paint_command("file.export.png");
    rest(tour);
    tour.shoot("endless-7-export")?;
    tour.paint_go(&["dialog/close"]);
    tour.paint_command("view.places");
    rest(tour);
    click_text(tour, "Ladybug")?;
    tour.shoot("endless-7-places")?;
    click_text(tour, "Zoom Movie...")?;
    rest(tour);
    tour.shoot("endless-7-zoom-movie")?;
    tour.paint_go(&["dialog/close", "dialog/new"]);
    rest(tour);
    click_text(tour, "Endless")?;
    rest(tour);
    tour.shoot("endless-8-new")?;
    tour.paint_go(&["dialog/close"]);
    super::to_the_hub(tour);
    rest(tour);
    tour.shoot("endless-9-start")?;
    super::open_paint(tour);
    let desk = tour.camera.size;
    for (name, size) in [("tablet", [1180, 820]), ("phone", [390, 844])] {
        tour.set("display.interface", RiceValue::Text(name.to_owned()));
        tour.camera.size = size;
        rest(tour);
        tour.paint_command("view.fit");
        rest(tour);
        tour.runtime.shell.clear_notices();
        tour.shoot(&format!("endless-10-{name}"))?;
        tour.paint_go(&["sheet/layers"]);
        rest(tour);
        tour.shoot(&format!("endless-11-{name}-layers"))?;
        tour.paint_go(&["sheet/close"]);
        tour.paint_go(&["dialog/new"]);
        rest(tour);
        tour.shoot(&format!("endless-12-{name}-new"))?;
        tour.paint_go(&["dialog/close"]);
        rest(tour);
    }
    tour.set("display.interface", RiceValue::Text("auto".to_owned()));
    tour.camera.size = desk;
    tour.settle();
    Ok(())
}
