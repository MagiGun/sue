//! The Cut List with an episode of 26 cuts in it: the evening one of them
//! waits for a train.

use sue_core::txn::Batch;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction};
use sue_paint::cuts::{self, Stage};
use sue_paint::{anim, doc, review, story};
use sue_rice::RiceValue;

use super::Tour;
use super::paint_dialogs::{click, texts};
use sue_wm::shared::{Claim, Session, SharedAsk, SharedFolder};

type Edit = Batch<Arena>;

const SIZE: [u32; 2] = [640, 360];
const CUTS: usize = 26;

fn change<T, E: ReversibleTransaction<Arena> + 'static>(
    tour: &mut Tour<'_>,
    edit: impl FnOnce(&Arena) -> Result<(E, T), String>,
) -> Result<T, String> {
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            let (edit, made) = edit(&cx.world.arena)?;
            cx.apply(sue_wm::ArenaEdit(edit))
                .map(|_| made)
                .map_err(|error| error.to_string())
        })
}

/// Cut `number`: a sky that goes from evening to night, hills, a line with
/// its poles, and the train further along in every cut.
fn painted(number: usize) -> RasterTile2D {
    let [w, h] = SIZE;
    let late = number as f32 / CUTS as f32;
    let near = [1.0, 1.7, 0.7][number % 3];
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| {
        let t = t.clamp(0.0, 1.0);
        [0, 1, 2].map(|at| a[at] + (b[at] - a[at]) * t)
    };
    let bytes = (0..w * h).flat_map(|at| {
        let (x, y) = ((at % w) as f32, (at / w) as f32);
        let (u, v) = (x / w as f32, y / h as f32);
        let top = mix([0.36, 0.45, 0.72], [0.06, 0.08, 0.2], late);
        let low = mix([0.98, 0.66, 0.42], [0.25, 0.2, 0.42], late);
        let mut color = mix(top, low, v * 1.5);
        let sun = (x - 440.0).hypot(y - 90.0 - late * 120.0);
        if sun < 34.0 * near {
            color = mix([1.0, 0.92, 0.7], [0.9, 0.9, 0.95], late);
        }
        let hill = 0.62 + 0.07 * (u * 7.0 + number as f32).sin() + 0.03 * (u * 17.0).sin();
        if v > hill {
            color = mix([0.3, 0.36, 0.38], [0.08, 0.1, 0.18], late);
        }
        let pole = (u * 5.0 * near + number as f32 * 0.31).fract();
        if v > 0.3 && v < 0.86 && pole < 0.02
            || (v - 0.32 - pole * (1.0 - pole) * 0.1).abs() < 0.004
        {
            color = [0.08, 0.08, 0.12];
        }
        if v > 0.82 {
            color = mix([0.45, 0.4, 0.36], [0.13, 0.12, 0.17], late);
        }
        let train = u * 1.6 - late * 1.9 + 0.5;
        let (from, to) = (0.8 - 0.14 * near, 0.84);
        if (0.0..1.0).contains(&train) && v > from && v < to {
            let pane = (train * 14.0).fract() > 0.3 && v < from + 0.07 * near && v > from + 0.02;
            color = if pane {
                [1.0, 0.9, 0.6]
            } else {
                [0.72, 0.22, 0.2]
            };
        }
        let [r, g, b] = color.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
        [r, g, b, 255]
    });
    RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, bytes.collect()).expect("a picture")
}

const NAMES: [&str; 7] = [
    "platform",
    "clock",
    "Mina waits",
    "rails",
    "the train comes",
    "faces",
    "last look",
];
const ARTISTS: [&str; 4] = ["Mina Ito", "Jonas", "R. Okada", ""];

fn episode(tour: &mut Tour<'_>) -> Result<Vec<EntityId>, String> {
    let pages = change(tour, |_| {
        let spec = doc::NewPicture {
            width: SIZE[0],
            height: SIZE[1],
            ..Default::default()
        };
        story::create(&spec, CUTS, "Episode 3", false).map(|(edit, _, pages)| (edit, pages))
    })?;
    for (at, page) in pages.iter().copied().enumerate() {
        let name = format!("c{:03} {}", at + 1, NAMES[at % NAMES.len()]);
        change(tour, |_| Ok((sue_core::txn::Rename::new(page, name), ())))?;
        change(tour, |arena| {
            doc::add_layer_pixels(arena, page, None, "Background".to_owned(), painted(at))
        })?;
        // The last two are only planned.
        if at + 2 < CUTS {
            let frames = 36 + (at as u32 * 29) % 90;
            change(tour, |arena| {
                Ok((anim::new_timeline(arena, page, 24, frames), ()))
            })?;
        }
        let stage = Stage::ALL.iter().rev().copied().nth(at / 4);
        let edits: [Option<Edit>; 3] =
            tour.runtime
                .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
                    let arena = &cx.world.arena;
                    [
                        cuts::set_stage(arena, &[page], stage),
                        cuts::set_artist(arena, &[page], ARTISTS[(at / 2) % ARTISTS.len()]),
                        cuts::set_retake(arena, &[page], at % 7 == 4),
                    ]
                });
        for edit in edits.into_iter().flatten() {
            change(tour, |_| Ok((edit, ())))?;
        }
        for note in 0..[0, 0, 2, 0, 1][at % 5] {
            let by = review::By {
                author: "Ann",
                date: "2026-12-30",
            };
            let text = ["Hold it longer", "The light is too warm"][note];
            change(tour, |arena| {
                Ok(review::add(arena, page, 0, None, by, text))
            })?;
        }
    }
    Ok(pages)
}

/// A picture once the small ones are there.
fn seen(tour: &mut Tour<'_>, name: &str) -> Result<(), String> {
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(60));
        tour.camera.now = tour.camera.now.max(sue_platform::time::Instant::now());
        tour.settle();
    }
    tour.shoot(name)
}

fn press(tour: &mut Tour<'_>, at: egui::Pos2, modifiers: egui::Modifiers) {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    };
    for event in [
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::PointerMoved(at),
        button(true),
        button(false),
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
    ] {
        tour.camera.input.push(vec![event]);
    }
    tour.settle();
}

/// Where the list shows `text`. The tabs over the canvas say the same.
fn place(tour: &mut Tour<'_>, text: &str) -> Result<egui::Rect, String> {
    let all = texts(tour);
    let head = all.iter().find(|(known, _)| known == "Cut List");
    let head = head.ok_or("no Cut List")?.1.bottom();
    let found = all
        .into_iter()
        .find(|(known, rect)| known == text && rect.top() > head);
    found
        .map(|(_, rect)| rect)
        .ok_or_else(|| format!("no {text}"))
}

/// The episode as a folder several people work in, a file for each cut,
/// with the tenth open here.
fn shared(tour: &mut Tour<'_>) -> Result<(), String> {
    let root = tour.home.join("Episode 3");
    std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let ask = |ask| sue_wm::ShellRequest::Shared(ask);
    tour.request(ask(SharedAsk::Begin(root.clone())));
    tour.request(ask(SharedAsk::PutIn(root.clone())));
    let folder = SharedFolder::at(&root).ok_or("no shared folder")?;
    for _ in 0..100 {
        super::team::arrive(tour);
        if folder.pages().is_ok_and(|pages| pages.len() == CUTS) {
            break;
        }
    }
    tour.runtime.shell.close_shared();
    let clock = sue_wm::unix_now();
    for (number, person) in [(4, "Jonas"), (13, "Mina Ito")] {
        let claim = Claim {
            session: Session::begin().id,
            person: person.to_owned(),
            computer: "STUDIO".to_owned(),
            page: format!("Page {number:03}.sue"),
            opened: clock,
            beat: clock,
            count: 9,
        };
        folder.claim(&claim).map_err(|error| error.to_string())?;
    }
    let page = root.join("Page 010.sue");
    tour.request(ask(SharedAsk::Open(page)));
    tour.settle();
    tour.paint_command("anim.cuts");
    super::team::arrive(tour);
    tour.runtime.shell.clear_notices();
    seen(tour, "cuts-7-shared")
}

/// `SUE_SNAPSHOT_ONLY=cuts`.
pub(super) fn scenes(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1600, 1000];
    let pages = episode(tour)?;
    super::open_paint(tour);
    tour.settle();
    tour.paint_command("view.fit");
    tour.runtime.shell.clear_notices();
    tour.paint_command("anim.cuts");
    seen(tour, "cuts-1-list")?;
    // Several picked.
    for (name, held) in [
        ("c003 Mina waits", egui::Modifiers::NONE),
        ("c006 faces", egui::Modifiers::SHIFT),
    ] {
        let at = place(tour, name)?.center();
        press(tour, at, held);
    }
    seen(tour, "cuts-2-picked")?;
    // The formats of the queue, and the settings for all of them.
    click(tour, "Add to Queue...")?;
    tour.shoot("cuts-3-formats")?;
    click(tour, "Movie...")?;
    tour.shoot("cuts-4-movie")?;
    click(tour, "One movie")?;
    tour.shoot("cuts-4-one-movie")?;
    click(tour, "Cancel")?;
    // Only the retakes.
    let all = texts(tour)
        .into_iter()
        .filter(|(text, _)| text == "All")
        .map(|(_, rect)| rect.center())
        .next()
        .ok_or("no Show")?;
    press(tour, all, egui::Modifiers::NONE);
    tour.shoot("cuts-5-show")?;
    click(tour, "Retakes")?;
    seen(tour, "cuts-6-retakes")?;
    let all = texts(tour)
        .into_iter()
        .filter(|(text, _)| text == "Retakes")
        .map(|(_, rect)| rect.center())
        .next()
        .ok_or("no Show")?;
    press(tour, all, egui::Modifiers::NONE);
    click(tour, "All")?;
    let mode = |name: &str| RiceValue::Text(name.to_owned());
    tour.set("display.interface", mode("tablet"));
    for (name, size) in [("wide", [1180, 820]), ("tall", [820, 1180])] {
        tour.camera.size = size;
        tour.settle();
        tour.paint_command("anim.cuts");
        seen(tour, &format!("cuts-8-tablet-{name}"))?;
    }
    tour.set("display.interface", mode("phone"));
    for (name, size) in [("tall", [360, 740]), ("short", [740, 360])] {
        tour.camera.size = size;
        tour.paint_go(&["sheet/close"]);
        tour.settle();
        tour.paint_command("anim.cuts");
        seen(tour, &format!("cuts-9-phone-{name}"))?;
    }
    debug_assert_eq!(pages.len(), CUTS);
    tour.set("display.interface", mode("desktop"));
    tour.camera.size = [1600, 1000];
    tour.settle();
    shared(tour)
}
