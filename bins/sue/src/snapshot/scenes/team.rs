//! Working together: the Review palette with notes on a picture, and the
//! window of a shared folder.

use std::path::Path;
use std::time::Duration;

use egui::{Event, Modifiers, PointerButton, Pos2, pos2};
use sue_core::SueFile;
use sue_platform::fs::project::{Stamp, write_if_unchanged};
use sue_wm::ShellRequest;
use sue_wm::shared::{Claim, Me, Saved, Session, SharedAsk, SharedFolder};

use super::super::Tour;
use super::paint_dialogs::click;

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A stroke of the pen through `points`.
fn stroke(tour: &mut Tour<'_>, points: &[Pos2]) {
    let input = &mut tour.camera.input;
    input.push(vec![Event::PointerMoved(points[0])]);
    input.push(vec![button(points[0], true)]);
    for pair in points.windows(2) {
        for step in 1..=6 {
            let at = pair[0].lerp(pair[1], step as f32 / 6.0);
            input.push(vec![Event::PointerMoved(at)]);
        }
    }
    let last = points[points.len() - 1];
    input.push(vec![button(last, false)]);
    tour.settle();
}

fn note(tour: &mut Tour<'_>, text: &str) -> Result<(), String> {
    click(tour, "New Note")?;
    tour.camera.input.push(vec![Event::Text(text.to_owned())]);
    tour.settle();
    click(tour, "Review")
}

pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            sue_paint::sample_picture(cx, 1600, 1200)
        });
    tour.camera.size = [1440, 900];
    super::open_paint(tour);
    super::paint_at_rest(tour);
    tour.paint_command("tool.pick.pen");
    tour.paint_command("window.review");
    tour.settle();
    tour.shoot("review-empty")?;
    note(tour, "Warmer light on the left side")?;
    note(tour, "This edge is too hard. Can it be softer?")?;
    click(tour, "Draw")?;
    let round: Vec<Pos2> = (0..=16)
        .map(|step| {
            let turn = step as f32 / 16.0 * std::f32::consts::TAU;
            pos2(820.0 + 70.0 * turn.cos(), 470.0 + 50.0 * turn.sin())
        })
        .collect();
    stroke(tour, &round);
    tour.shoot("review-drawing")?;
    click(tour, "Done Drawing")?;
    click(tour, "Answer")?;
    tour.camera
        .input
        .push(vec![Event::Text("Yes, I will do it tomorrow".to_owned())]);
    let enter = |pressed| Event::Key {
        key: egui::Key::Enter,
        physical_key: Some(egui::Key::Enter),
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    tour.camera.input.push(vec![enter(true)]);
    tour.camera.input.push(vec![enter(false)]);
    tour.settle();
    tour.shoot("review-notes")?;
    shared(tour)
}

/// Lets the shared folder's job and the pictures of its cards arrive.
pub(super) fn arrive(tour: &mut Tour<'_>) {
    for _ in 0..12 {
        std::thread::sleep(Duration::from_millis(50));
        tour.camera.now += Duration::from_millis(110);
        tour.runtime
            .timer(&mut tour.camera.painter, tour.camera.now);
    }
    for _ in 0..3 {
        tour.settle();
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// A folder three people draw a comic in.
fn shared(tour: &mut Tour<'_>) -> Result<(), String> {
    let root = tour.home.join("Moonlight Comic");
    let why = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(&root).map_err(why)?;
    let ask = |ask| ShellRequest::Shared(ask);
    tour.request(ask(SharedAsk::Window));
    tour.settle();
    tour.shoot("shared-choose")?;
    tour.runtime.shell.close_shared();
    let folder = SharedFolder::begin(&root).map_err(why)?;
    let clock = sue_wm::unix_now();
    let me = |person: &str, computer: &str, ago: u64| Me {
        person: person.to_owned(),
        computer: computer.to_owned(),
        clock: clock - ago,
    };
    let own = root.join("Page 001.sue");
    tour.runtime.save_project_to(&own)?;
    let bytes = std::fs::read(&own).map_err(why)?;
    let write = |path: &Path, expected: Option<Stamp>, file: &SueFile| {
        let bytes = file.to_bytes();
        write_if_unchanged(path, expected, &bytes).map(|()| Some(Stamp::of_bytes(&bytes)))
    };
    let people = [
        (2, me("Ann", "STUDIO", 7_200)),
        (3, me("Bob", "LAPTOP", 1_500)),
        (4, me("Ann", "STUDIO", 90_000)),
        (5, me("Cleo", "DESK", 300)),
    ];
    for (number, who) in &people {
        let page = root.join(format!("Page {number:03}.sue"));
        let mut file = SueFile::from_bytes(&bytes).map_err(|error| error.to_string())?;
        // A page of its own, not one made from Page 001.
        Saved::take_out(&mut file);
        let mut session = Session::begin();
        let mut stamp = None;
        for back in [6_000, 3_000, 0] {
            let who = Me {
                clock: who.clock - back,
                ..who.clone()
            };
            let version = session.next_version();
            stamp = folder
                .save(&page, &mut file, stamp, &who, version, &write)
                .map_err(why)?
                .stamp;
        }
        if *number == 3 {
            let claim = Claim {
                session: session.id.clone(),
                person: who.person.clone(),
                computer: who.computer.clone(),
                page: "Page 003.sue".to_owned(),
                opened: who.clock,
                beat: clock,
                count: 25,
            };
            folder.claim(&claim).map_err(why)?;
        }
    }
    let half = root.join("Page 006.sue");
    std::fs::write(half, &bytes[..bytes.len() / 2]).map_err(why)?;
    tour.request(ask(SharedAsk::Window));
    arrive(tour);
    tour.shoot("shared-folder")?;
    click(tour, "Page 003")?;
    arrive(tour);
    tour.shoot("shared-warning")?;
    click(tour, "Cancel")?;
    tour.request(ask(SharedAsk::Window));
    arrive(tour);
    let page = root.join("Page 003.sue");
    tour.request(ask(SharedAsk::Earlier(page)));
    arrive(tour);
    tour.shoot("shared-earlier")
}
