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
        (600.0, [false, true, true]),
        (460.0, [false, false, true]),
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
    let all = List::read(&arena, pages[0], &Show::All);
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
    let some = List::read(&arena, pages[0], &Show::Retakes);
    assert_eq!(some.shown, [1, 3]);
    assert_eq!(some.landing(pages[3], 0), Some(1));
    assert_eq!(some.landing(pages[1], 2), Some(3));
    assert_eq!(some.landing(pages[1], 1), Some(2));
}

#[test]
fn what_nobody_has_any_more_shows_everything_again() {
    let (arena, pages) = episode(2);
    let list = List::read(&arena, pages[0], &Show::Stage(Stage::Keys));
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
