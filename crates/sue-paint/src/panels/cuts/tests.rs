use super::*;
use crate::doc::NewPicture;
use sue_core::ReversibleTransaction;

fn episode(pages: usize) -> (Arena, Vec<EntityId>) {
    let mut arena = Arena::new();
    let spec = NewPicture {
        width: 16,
        height: 9,
        ..NewPicture::default()
    };
    let (mut edit, _, pages) = story::create(&spec, pages, "Episode", false).unwrap();
    edit.apply(&mut arena).unwrap();
    (arena, pages)
}

#[test]
fn columns_go_one_after_another_and_never_overlap() {
    let edges = |columns: &Columns| {
        let mut all = vec![columns.number, columns.name, columns.stage];
        all.extend([columns.retake, columns.notes]);
        all.extend(
            [columns.picture, columns.length, columns.artist]
                .into_iter()
                .flatten(),
        );
        all.sort_by(|a, b| a[0].total_cmp(&b[0]));
        all
    };
    let kinds = |columns: &Columns| {
        [columns.picture, columns.artist, columns.length].map(|column| column.is_some())
    };
    for (wide, some) in [
        (780.0, [true, true, true]),
        (620.0, [false, true, true]),
        (480.0, [false, false, true]),
        (374.0, [false, false, false]),
    ] {
        let columns = Columns::new(8.0, wide - 8.0, 36.0, 8.0);
        assert_eq!(kinds(&columns), some, "at {wide}");
        let edges = edges(&columns);
        assert!(
            edges.windows(2).all(|two| two[0][1] < two[1][0]),
            "{edges:?}"
        );
        assert!(columns.name[1] - columns.name[0] >= 60.0, "at {wide}");
        assert!(edges[edges.len() - 1][1] <= wide);
    }
}

#[test]
fn a_cut_lands_between_the_rows_it_is_let_go_between() {
    let (mut arena, pages) = episode(5);
    let all = List::read(&arena, pages[0], &Show::All, None);
    // Before the first, after the last, and where it is already.
    assert_eq!(all.landing(pages[2], 0), Some(0));
    assert_eq!(all.landing(pages[2], 5), Some(4));
    assert_eq!(all.landing(pages[2], 2), Some(2));
    assert_eq!(all.landing(pages[2], 3), Some(2));
    assert_eq!(all.landing(pages[0], 2), Some(1));
    // With only the second and fourth cut shown it lands beside those.
    let marked = [pages[1], pages[3]];
    cuts::set_retake(&arena, &marked, true)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let some = List::read(&arena, pages[0], &Show::Retakes, None);
    assert_eq!(some.shown, [1, 3]);
    assert_eq!(some.landing(pages[3], 0), Some(1));
    assert_eq!(some.landing(pages[1], 2), Some(3));
    assert_eq!(some.landing(pages[1], 1), Some(2));
}

#[test]
fn the_files_beside_the_open_one_are_rows_that_only_show() {
    use sue_wm::shared::{Look, Page, PageFile};
    let (mut arena, pages) = episode(2);
    let (other, others) = episode(1);
    cuts::set_stage(&arena, &pages, Some(Stage::Color))
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let page = |name: &str, card| PageSeen {
        page: Page {
            path: format!("folder/{name}.sue").into(),
            name: name.to_owned(),
            file: PageFile::Whole(None),
            modified: 1,
            card,
        },
        look: Look::default(),
        open: Vec::new(),
    };
    let told = cuts::card(&other, others[0]);
    let folder = |open: &str| Pages {
        open: format!("folder/{open}.sue").into(),
        all: vec![
            page("Page 001", Some(told.clone())),
            page("Page 002", None),
            page("Page 003", None),
        ],
    };
    let mut ui = CutsUi::default();
    assert_eq!(ui.list(&arena, pages[0]).cuts.len(), 2);
    // The open file has two cuts, between those of the others.
    ui.see(Some(folder("Page 002")));
    let list = ui.list(&arena, pages[0]);
    assert_eq!(list.own, 1..3);
    let numbers: Vec<usize> = list.cuts.iter().map(|cut| cut.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4]);
    let ids: Vec<EntityId> = list.cuts.iter().map(|cut| cut.id).collect();
    assert_eq!(ids[1..3], pages);
    assert!(list.holds(ids[1]) && !list.holds(ids[0]) && !list.holds(ids[3]));
    assert_eq!(list.cuts[3].name, "Page 003");
    // A cut stays in its file wherever it is let go.
    assert_eq!(list.landing(ids[1], 4), Some(1));
    assert_eq!(list.landing(ids[2], 0), Some(0));
    assert_eq!(list.landing(ids[0], 3), None);
    // A change is for the picked cuts of the open file; a copied table
    // has all of them.
    ui.picked = ids.iter().copied().collect();
    assert_eq!(ui.targets(&list, ids[1]), pages);
    assert_eq!(ui.meant(&list), ids);
    // A file that is not in the folder yet comes last.
    ui.see(Some(folder("Page 009")));
    assert_eq!(ui.list(&arena, pages[0]).own, 3..5);
    ui.see(None);
    assert_eq!(ui.list(&arena, pages[0]).own, 0..2);
}

#[test]
fn what_nobody_has_any_more_shows_everything_again() {
    let (arena, pages) = episode(2);
    let list = List::read(&arena, pages[0], &Show::Stage(Stage::Keys), None);
    assert_eq!((list.show.clone(), list.shown.len()), (Show::All, 2));
}

#[test]
fn clicks_pick_one_more_or_a_range() {
    let (arena, pages) = episode(5);
    let mut ui = CutsUi::default();
    let list = ui.list(&arena, pages[0]);
    let (none, ctrl, shift) = (
        egui::Modifiers::NONE,
        egui::Modifiers::COMMAND,
        egui::Modifiers::SHIFT,
    );
    ui.click(&list, pages[1], none, false);
    ui.click(&list, pages[3], shift, false);
    assert_eq!(ui.picked_in_order(&list), pages[1..4]);
    ui.click(&list, pages[2], ctrl, false);
    assert_eq!(ui.picked_in_order(&list), [pages[1], pages[3]]);
    // A change in a picked row is for all of them, in another only for it.
    assert_eq!(ui.targets(&list, pages[3]), [pages[1], pages[3]]);
    assert_eq!(ui.meant(&list), [pages[1], pages[3]]);
    assert_eq!(ui.targets(&list, pages[0]), [pages[0]]);
    // One picked cut is no reason to leave the others out.
    assert_eq!(ui.meant(&list), pages);
}
