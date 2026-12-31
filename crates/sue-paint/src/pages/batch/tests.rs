use super::*;
use crate::doc::NewPicture;
use sue_core::txn::SetProperty;

/// A story of `count` pages of 40 by 60, the first two combined when
/// `spread`, with a dot of its number on each page's ink layer.
fn story_of(count: usize, spread: bool, right: bool) -> (Arena, EntityId) {
    let mut arena = Arena::new();
    let spec = NewPicture {
        width: 40,
        height: 60,
        ..NewPicture::default()
    };
    let (mut edit, story, ids) = story::create(&spec, count, "Book", right).unwrap();
    edit.apply(&mut arena).unwrap();
    for (index, page) in ids.iter().enumerate() {
        let layer = ink(&arena, *page);
        let shade = 10 * (index as u8 + 1);
        doc::raster_mut(&mut arena, layer)
            .unwrap()
            .bytes_mut()
            .unwrap()[..4]
            .copy_from_slice(&[shade, 0, 0, 255]);
    }
    if spread {
        // The earlier page is on the side of the binding.
        let [left, other] = if right { [1, 0] } else { [0, 1] };
        let mut edit = story::combine(&arena, story, ids[left], ids[other]).unwrap();
        edit.apply(&mut arena).unwrap();
    }
    (arena, story)
}

fn ink(arena: &Arena, page: EntityId) -> EntityId {
    let layers = doc::layers(arena, page);
    let raster = |info: &&doc::LayerInfo| info.kind == sue_model::picture::LayerKind::Raster;
    layers.iter().find(raster).unwrap().id
}

fn settings() -> PageExport {
    PageExport::new(&sue_rice::RiceSchema::default())
}

fn names(arena: &Arena, story: EntityId, settings: &PageExport) -> Vec<String> {
    let extension = settings.extension();
    Book::read(arena, story)
        .plan(settings, Path::new(""), "Book", extension)
        .into_iter()
        .flat_map(|work| work.files)
        .map(|(_, path)| path.to_string_lossy().replace('\\', "/"))
        .collect()
}

/// Writes the story as `settings` say into a new folder and reads each
/// file back.
fn written(arena: &Arena, story: EntityId, settings: &PageExport) -> Vec<(String, RasterTile2D)> {
    let dir = std::env::temp_dir().join(format!("sue-batch-{}", EntityId::new()));
    let book = Book::read(arena, story);
    let work = book.plan(settings, &dir, "Book", settings.extension());
    let paths: Vec<PathBuf> = work
        .iter()
        .flat_map(|work| work.files.iter().map(|(_, path)| path.clone()))
        .collect();
    let none = || book.pages.iter().map(|_| None).collect::<Vec<_>>();
    let mut job = Job {
        press: none(),
        separations: book.pages.iter().map(|_| None).collect(),
        arena: arena.clone(),
        numbers: book.numbers.clone(),
        pages: book.pages.clone(),
        settings: settings.clone(),
        work,
    };
    assert_eq!(job.write(&paths[0], Steps::NOW).unwrap(), paths.len());
    let read = paths
        .iter()
        .map(|path| {
            let name = path.strip_prefix(&dir).unwrap().to_string_lossy();
            let bytes = std::fs::read(path).unwrap();
            let tile = sue_io::picture_ops::read_picture(path, &bytes).unwrap();
            (name.replace('\\', "/"), tile)
        })
        .collect();
    std::fs::remove_dir_all(&dir).unwrap();
    read
}

#[test]
fn files_are_numbered_by_the_page_of_the_book() {
    let (arena, story) = story_of(4, false, false);
    let mut plain = settings();
    let all = [
        "Book-001.png",
        "Book-002.png",
        "Book-003.png",
        "Book-004.png",
    ];
    assert_eq!(names(&arena, story, &plain), all);
    // A part keeps the numbers, also when typed the wrong way round.
    plain.range = Some([3, 2]);
    assert_eq!(names(&arena, story, &plain), all[1..3]);

    let (arena, story) = story_of(4, true, false);
    let mut spread = settings();
    assert_eq!(
        names(&arena, story, &spread),
        ["Book-001-002.png", "Book-003.png", "Book-004.png"]
    );
    spread.split = true;
    assert_eq!(names(&arena, story, &spread), all);
    spread.range = Some([2, 3]);
    assert_eq!(names(&arena, story, &spread), all[1..3]);
    // Layers stay together, whatever was asked of pictures before.
    spread.layered = Some(0);
    assert_eq!(
        names(&arena, story, &spread),
        ["Book-001-002.psd", "Book-003.psd"]
    );
}

#[test]
fn two_pages_combined_come_apart_in_reading_order() {
    for right in [false, true] {
        let (arena, story) = story_of(3, true, right);
        let mut both = settings();
        let whole = written(&arena, story, &both);
        assert_eq!((whole[0].1.width(), whole[0].1.height()), (80, 60));
        both.split = true;
        let apart = written(&arena, story, &both);
        assert_eq!(apart.len(), 3);
        for (index, (name, tile)) in apart.iter().enumerate() {
            assert_eq!(*name, format!("Book-{:03}.png", index + 1));
            assert_eq!((tile.width(), tile.height()), (40, 60));
            let dot = tile.bytes().unwrap()[0];
            assert_eq!(dot, 10 * (index as u8 + 1), "right bound {right}: {name}");
        }
    }
}

#[test]
fn a_width_is_one_pages_and_the_bleed_can_go() {
    let (mut arena, story) = story_of(3, true, false);
    let mut sized = settings();
    sized.picture.size = SizeMode::Width;
    sized.picture.width = 20.0;
    let sizes = |all: &[(String, RasterTile2D)]| -> Vec<(u32, u32)> {
        all.iter()
            .map(|(_, tile)| (tile.width(), tile.height()))
            .collect()
    };
    assert_eq!(sizes(&written(&arena, story, &sized)), [(40, 30), (20, 30)]);

    // 5 pixels of bleed on every side.
    for page in story::pages(&arena, story) {
        let dpi = arena
            .get_by_id(page)
            .unwrap()
            .property(sue_model::picture::DPI)
            .and_then(sue_core::Value::as_f64)
            .unwrap();
        SetProperty::new(page, story::PAGE_BLEED, 5.0 * 25.4 / dpi)
            .apply(&mut arena)
            .unwrap();
    }
    let mut trimmed = settings();
    trimmed.trim = true;
    assert_eq!(
        sizes(&written(&arena, story, &trimmed)),
        [(70, 50), (30, 50)]
    );
    trimmed.split = true;
    assert_eq!(sizes(&written(&arena, story, &trimmed)), [(30, 50); 3]);
}

#[test]
fn layer_comps_go_to_folders_of_their_own() {
    let (mut arena, story) = story_of(2, false, false);
    let pages = story::pages(&arena, story);
    let layer = ink(&arena, pages[0]);
    let shown = comps::capture(&arena, pages[0], "Day");
    let mut hidden = comps::capture(&arena, pages[0], "Night/1");
    for state in &mut hidden.states {
        state.visible &= state.layer != layer;
    }
    SetProperty::new(pages[0], comps::COMPS, comps::encode(&[shown, hidden]))
        .apply(&mut arena)
        .unwrap();

    let mut every = settings();
    every.comps = Comps::Every;
    every.only_with = true;
    let files = written(&arena, story, &every);
    assert_eq!(files[0].0, "Day/Book-001.png");
    assert_eq!(files[1].0, "Night_1/Book-001.png");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].1.bytes().unwrap()[..3], [10, 0, 0]);
    assert_eq!(files[1].1.bytes().unwrap()[..3], [255, 255, 255]);

    // The page without comps goes with each set as it is.
    every.only_with = false;
    assert_eq!(written(&arena, story, &every).len(), 4);
    // One comp needs no folder.
    every.comps = Comps::One("Night/1".to_owned());
    let one = written(&arena, story, &every);
    assert_eq!(one[0].0, "Book-001.png");
    assert_eq!(one[0].1.bytes().unwrap()[..3], [255, 255, 255]);
    assert_eq!(one[1].1.bytes().unwrap()[..3], [20, 0, 0]);
}

#[test]
fn folder_names_never_meet() {
    let names = ["Day", "day", "a:b", "a?b", "..", "End. "].map(str::to_owned);
    assert_eq!(
        folder_names(&names),
        ["Day", "day 2", "a_b", "a_b 2", "_", "End"]
    );
}

/// What was written before there was a dialog is written the same still.
#[test]
fn untouched_settings_write_the_same_bytes_as_before() {
    let (arena, story) = story_of(1, false, false);
    let flat = flatten(&arena, story::pages(&arena, story)[0], 0).unwrap();
    for (_, extensions) in sue_io::PICTURE_SAVE_TYPES {
        let mut plain = settings();
        assert!(plain.choose_format(extensions[0]));
        let effort = crate::studio::JXL_EFFORT;
        assert_eq!(
            plain.picture.export(&flat, None),
            sue_io::encode_for(&flat, extensions[0], 90, effort, None),
            "{}",
            extensions[0]
        );
    }
}
