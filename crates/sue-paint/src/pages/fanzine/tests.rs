use super::*;
use crate::doc::NewPicture;
use sue_core::ReversibleTransaction;
use sue_core::txn::{Batch, SetProperty};

const DPI: f64 = 100.0;

/// A story of `count` A5 pages of 100 dots an inch with 3 mm of bleed,
/// the first two combined when `spread`. A row of dots tells each page:
/// its number at its own top left corner, bleed and all.
fn story_of(count: usize, spread: bool, right: bool) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let spec = NewPicture {
        width: px(148.0 + 6.0),
        height: px(210.0 + 6.0),
        dpi: DPI,
        ..NewPicture::default()
    };
    let (mut edit, story, ids) = story::create(&spec, count, "Book", right).unwrap();
    edit.apply(&mut arena).unwrap();
    for (index, page) in ids.iter().enumerate() {
        mark(&mut arena, *page, 0, index as u8 + 1);
    }
    if spread {
        // The earlier page is on the side of the binding.
        let [left, right] = if right { [1, 0] } else { [0, 1] };
        let mut edit = story::combine(&arena, story, ids[left], ids[right]).unwrap();
        edit.apply(&mut arena).unwrap();
    }
    (arena, story)
}

fn px(mm: f64) -> u32 {
    (mm * DPI / MM).round() as u32
}

/// A dot of ten times `number` at the top left of `page`, `x` along.
fn mark(arena: &mut Arena, page: EntityId, x: usize, number: u8) {
    let layer = doc::layers(arena, page)
        .into_iter()
        .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .unwrap()
        .id;
    let tile = doc::raster_mut(arena, layer).unwrap();
    tile.bytes_mut().unwrap()[x * 4..x * 4 + 4].copy_from_slice(&[number * 10, 0, 0, 255]);
}

fn job(arena: &Arena, story: EntityId, change: impl FnOnce(&mut PrintData)) -> Job {
    let pages = story::pages(arena, story);
    let right = story::bound_right(arena, story);
    let all = leaves(arena, &pages, right, None).unwrap();
    let mut data = PrintData::of(&all, right);
    change(&mut data);
    Job {
        arena: arena.clone(),
        leaves: leaves(arena, &pages, data.right_bound, data.range).unwrap(),
        finish: data.finish(all[0].finished()),
        data,
        press: Vec::new(),
        title: "Book".to_owned(),
        author: String::new(),
    }
}

fn sheets(job: &Job) -> Vec<RasterTile2D> {
    let mut next = job.sheets(Steps::NOW);
    (0..job.leaves.len()).map(|at| next(at).unwrap()).collect()
}

/// What the dialog says about the story, all its pages looked at.
fn said(arena: &Arena, story: EntityId, change: impl FnOnce(&mut PrintData)) -> Vec<String> {
    let mut form = Fanzine::new(arena, story, None, None).unwrap();
    change(&mut form.data);
    for _ in 0..1000 {
        let (problems, done) = form.problems(arena);
        if done {
            return problems;
        }
    }
    panic!("the pages were never all looked at");
}

#[test]
fn a_page_as_asked_for_is_written_pixel_for_pixel() {
    let (arena, story) = story_of(4, false, false);
    let job = job(&arena, story, |_| {});
    assert!((job.data.bleed - 3.0).abs() < 0.06, "{}", job.data.bleed);
    for (index, sheet) in sheets(&job).iter().enumerate() {
        let page = job.leaves[index].page;
        let flat = flatten(&arena, page, index).unwrap();
        assert_eq!(sheet.bytes(), flat.bytes());
        assert_eq!(sheet.bytes().unwrap()[0], 10 * (index as u8 + 1));
    }
}

#[test]
fn two_pages_combined_are_two_sheets_in_reading_order() {
    for right in [false, true] {
        let (arena, story) = story_of(4, true, right);
        let job = job(&arena, story, |_| {});
        let numbers: Vec<usize> = job.leaves.iter().map(|leaf| leaf.number).collect();
        assert_eq!(numbers, [1, 2, 3, 4]);
        for (index, sheet) in sheets(&job).iter().enumerate() {
            assert_eq!([sheet.width(), sheet.height()], [px(154.0), px(216.0)]);
            let first = sheet.bytes().unwrap()[0];
            assert_eq!(first, 10 * (index as u8 + 1), "bound right: {right}");
        }
    }
}

#[test]
fn another_size_scales_the_page_and_keeps_all_of_it() {
    let (mut arena, story) = story_of(4, false, false);
    // Something at each corner of the finished page.
    let page = story::pages(&arena, story)[0];
    let layer = doc::layers(&arena, page)
        .into_iter()
        .find(|info| info.kind == sue_model::picture::LayerKind::Raster)
        .unwrap()
        .id;
    let bleed = px(3.0) as usize;
    let tile = doc::raster_mut(&mut arena, layer).unwrap();
    let (wide, high) = (tile.width() as usize, tile.height() as usize);
    let bytes = tile.bytes_mut().unwrap();
    for y in bleed..high - bleed {
        for x in bleed..wide - bleed {
            let edge = x < bleed + 20 || x >= wide - bleed - 20;
            if edge && (y < bleed + 20 || y >= high - bleed - 20) {
                bytes[(y * wide + x) * 4..][..4].copy_from_slice(&[0, 0, 0, 255]);
            }
        }
    }
    // A4 has the shape of A5; a comic book is narrower.
    for finish in [0, 5] {
        let job = job(&arena, story, |data| {
            data.finish = Finish::Known(finish);
            data.dpi = 200.0;
            data.bleed = 4.0;
        });
        let [width, height] = FINISH[finish].1;
        let side = |mm: f64| ((mm + 8.0) * 200.0 / MM).round() as u32;
        let sheet = &sheets(&job)[0];
        assert_eq!([sheet.width(), sheet.height()], [side(width), side(height)]);
        let bytes = sheet.bytes().unwrap();
        let dark = |[left, top]: [bool; 2]| {
            let (w, h) = (sheet.width() as usize, sheet.height() as usize);
            (0..h / 2)
                .flat_map(|y| (0..w / 2).map(move |x| (x, y)))
                .filter(|(x, y)| {
                    let x = if left { *x } else { w - 1 - x };
                    let y = if top { *y } else { h - 1 - y };
                    let at = (y * w + x) * 4;
                    bytes[at] < 100 && bytes[at + 3] > 200
                })
                .count()
        };
        let counts = [[true, true], [false, true], [true, false], [false, false]].map(dark);
        assert!(counts.iter().all(|count| *count > 800), "{counts:?}");
        let most = counts.iter().max().unwrap();
        let least = counts.iter().min().unwrap();
        assert!(
            most - least < most / 10,
            "the page is off center: {counts:?}"
        );
    }
}

#[test]
fn a_printer_s_reasons_are_listed_with_their_pages() {
    let (mut arena, story) = story_of(4, false, false);
    let ok = |data: &mut PrintData| data.dpi = 300.0;
    // 100 dots an inch and no page numbers are all that is wrong.
    let base = said(&arena, story, ok);
    let low = tr!("fanzine-low-page", dpi = 100, least = 300);
    let low = tr!("fanzine-on-pages", pages = "1 - 4", text = low);
    assert!(base.contains(&low), "{base:?}");
    assert!(base.contains(&tr!("fanzine-no-numbers")), "{base:?}");
    assert_eq!(base.len(), 2, "{base:?}");

    // One page more, one without bleed and with dots.
    let ids = story::pages(&arena, story);
    let mut edit = Batch::new("change")
        .then(SetProperty::new(ids[1], story::PAGE_BLEED, 1.0))
        .then(SetProperty::new(story, story::FOLIO, true));
    edit.apply(&mut arena).unwrap();
    let said_now = said(&arena, story, |data| {
        data.dpi = 100.0;
        data.bleed = 2.0;
        data.finish = Finish::Own([148.0, 100.0]);
    });
    let has = |text: String| said_now.iter().any(|line| line.contains(&text));
    assert!(has(tr!("fanzine-small-bleed")), "{said_now:?}");
    assert!(has(tr!("fanzine-low", dpi = 100, least = 300)));
    assert!(has(tr!("fanzine-other-shape")), "{said_now:?}");

    let (arena, story) = story_of(5, true, true);
    let count = tr!("fanzine-count", count = 5, next = 8);
    assert!(said(&arena, story, ok).contains(&count));
    // A part of a book has any number of pages.
    assert!(!said(&arena, story, |data| data.range = Some([1, 3])).contains(&count));
}

#[test]
fn runs_of_pages_are_said_once() {
    let on = |pages: &[usize], text: &str| -> Vec<([usize; 2], String)> {
        pages
            .iter()
            .map(|page| ([*page; 2], text.to_owned()))
            .collect()
    };
    let mut found = on(&[1, 2, 3, 6], "Low.");
    found.extend(on(&[4], "No bleed."));
    assert_eq!(
        gathered(found),
        [
            tr!("fanzine-on-pages", pages = "1 - 3, 6", text = "Low."),
            tr!("fanzine-on-page", page = "4", text = "No bleed.")
        ]
    );
}

#[test]
fn cmyk_is_written_with_the_press_profile() {
    let (arena, story) = story_of(4, true, false);
    let icc = include_bytes!("../../../../sue-io/src/press/test-press.icc");
    let profile = sue_io::press::PressProfile::from_icc(icc.to_vec()).unwrap();
    let dir = std::env::var_os("SUE_TEST_COMICS_OUT")
        .map_or_else(std::env::temp_dir, PathBuf::from)
        .join(format!("sue-fanzine-cmyk-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for write in [Write::Tiff, Write::Pdf] {
        let mut job = job(&arena, story, |data| {
            data.write = write;
            data.color = Color::Cmyk;
        });
        job.press = job
            .leaves
            .iter()
            .map(|_| Separation::new(profile.clone(), true, &[]))
            .collect();
        let path = dir.join(format!("Book.{}", write.extension()));
        let done = job.write(&path, Steps::NOW).unwrap();
        if write == Write::Pdf {
            assert_eq!((done.frames, done.files), (4, 1));
            let bytes = std::fs::read(&path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert_eq!(text.matches("/Subtype /Image").count(), 4);
            assert!(text.contains("/N 4"), "a color space of four inks");
        } else {
            assert_eq!(done.files, 4);
            for number in 1..=4 {
                let file = dir.join(format!("Book-{number:03}.tiff"));
                assert!(std::fs::metadata(file).unwrap().len() > 0);
            }
        }
    }
    // Kept only where a person asked for the files.
    if std::env::var_os("SUE_TEST_COMICS_OUT").is_none() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
