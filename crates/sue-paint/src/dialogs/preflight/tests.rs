use sue_core::{Arena, EntityId, UndoStack};
use sue_model::picture;

use super::{Preflight, PrintSettings};
use crate::{doc, lettering, story};

fn book(count: usize) -> (Arena, UndoStack<Arena>, Vec<EntityId>) {
    let spec = doc::NewPicture {
        width: 600,
        height: 780,
        dpi: 300.,
        ..doc::NewPicture::default()
    };
    let mut arena = Arena::new();
    let mut history = UndoStack::new();
    let (edit, _, pages) = story::create(&spec, count, "Pages", true).unwrap();
    history.apply(&mut arena, edit).unwrap();
    (arena, history, pages)
}

fn scan(report: &mut Preflight, arena: &Arena, print: Option<PrintSettings>) {
    // A slow debug build may use one frame per page for outline measurement.
    for _ in 0..32 {
        report.advance(arena, print);
        if report.ready() {
            return;
        }
    }
    panic!("unfinished report {report:?}");
}

#[test]
fn whole_book_reports_page_differences_and_visits_each_finding_in_order() {
    let (mut arena, mut history, pages) = book(4);
    history
        .apply(&mut arena, doc::set(pages[1], picture::DPI, 150.))
        .unwrap();
    history
        .apply(&mut arena, doc::set(pages[3], story::PAGE_BLEED, 0.))
        .unwrap();
    let before = arena.revision();
    let mut report = Preflight::new(&arena, pages[0], true);
    scan(&mut report, &arena, None);
    assert!(report.page().findings.is_empty());
    assert_eq!(
        report.pages[1].findings.len(),
        3,
        "different size, different dpi and low ppi"
    );
    assert_eq!(
        report.pages[3].findings.len(),
        2,
        "no bleed and different finished size"
    );
    let mut visited = Vec::new();
    for _ in 0..6 {
        report.step(true);
        visited.push((report.page().number, report.issue));
    }
    assert_eq!(visited, [(2, 0), (2, 1), (2, 2), (4, 0), (4, 1), (2, 0)]);
    report.step(false);
    assert_eq!((report.page().number, report.issue), (4, 1));
    let text = report.report();
    assert!(text.contains(&tr!("preflight-no-bleed")));
    assert!(text.contains(&tr!("preflight-low-ppi", ppi = 150, target = 300)));
    assert_eq!(arena.revision(), before);
}

#[test]
fn changing_print_scope_scale_and_target_updates_only_the_expected_results() {
    let (arena, _, pages) = book(3);
    let mut print = PrintSettings {
        all_pages: false,
        size: 2,
        percent: 500.,
        ..PrintSettings::default()
    };
    let mut report = Preflight::new(&arena, pages[1], true);
    scan(&mut report, &arena, Some(print));
    assert_eq!(report.pages.len(), 1);
    assert_eq!(report.page().number, 2);
    assert_eq!(report.page().printed.unwrap()[2], 60);
    assert_eq!(report.page().findings.len(), 2, "crop plus low resolution");
    report.target = 50.;
    scan(&mut report, &arena, Some(print));
    assert_eq!(report.page().findings.len(), 1);
    assert_eq!(report.finding().unwrap().message, tr!("publishing-cropped"));
    print.percent = 100.;
    print.all_pages = true;
    scan(&mut report, &arena, Some(print));
    assert_eq!(report.pages.len(), 3);
    assert_eq!(report.page().id, pages[1]);
    assert!(report.pages.iter().all(|p| p.findings.is_empty()));
    assert_eq!(report.target, 50.);
}

#[test]
fn spreads_are_not_counted_as_size_mistakes_and_invalid_settings_stay_visible() {
    let (mut arena, mut history, pages) = book(4);
    history
        .apply(&mut arena, doc::set(pages[1], picture::WIDTH, 1200_i64))
        .unwrap();
    history
        .apply(&mut arena, doc::set(pages[1], story::SPREAD, true))
        .unwrap();
    history
        .apply(&mut arena, doc::set(pages[2], picture::DPI, 0.))
        .unwrap();
    history
        .apply(&mut arena, doc::set(pages[3], story::PAGE_BLEED, 250.))
        .unwrap();
    let mut report = Preflight::new(&arena, pages[0], true);
    scan(&mut report, &arena, None);
    assert!(report.pages[1].findings.is_empty());
    assert!(report.pages[2].spec.is_none());
    assert_eq!(report.pages[2].findings.len(), 1);
    assert!(report.report().contains(&tr!("preflight-clamped-bleed")));
}

#[test]
fn an_oversized_generated_page_number_is_flagged_without_an_editable_layer() {
    let (mut arena, mut history, pages) = book(1);
    let story = story::story_of(&arena, pages[0]).unwrap();
    history
        .apply(&mut arena, doc::set(story, story::FOLIO, true))
        .unwrap();
    history
        .apply(&mut arena, doc::set(story, story::FOLIO_SIZE, 240.))
        .unwrap();
    let mut report = Preflight::new(&arena, pages[0], true);
    scan(&mut report, &arena, None);
    let finding = report.finding().unwrap();
    assert!(finding.layer.is_none());
    assert!(finding.bounds.is_some());
    assert_eq!(finding.message, tr!("preflight-folio", number = "1"));
}

#[test]
fn offset_lettering_is_checked_against_canvas_trim_and_inner_border() {
    let (mut arena, mut history, pages) = book(1);
    let page = pages[0];
    let mut text = lettering::Lettering::new([180., 230.], [20; 3]);
    text.content = "Word".to_owned();
    let layer = lettering::text_layer(&text, 600, 780).unwrap();
    let id = layer.id();
    let spawn = doc::landed(&arena, page, None, layer);
    history.apply(&mut arena, spawn).unwrap();
    let mut report = Preflight::new(&arena, page, true);
    scan(&mut report, &arena, None);
    assert!(report.page().findings.is_empty());
    for (offset, expected) in [
        (-105_i64, tr!("preflight-inner", name = "Word")),
        (-170, tr!("preflight-outside-trim", name = "Word")),
        (-210, tr!("webtoon-clipped-text", name = "Word")),
    ] {
        history
            .apply(&mut arena, doc::set(id, picture::X, offset))
            .unwrap();
        scan(&mut report, &arena, None);
        let issue = report.finding().unwrap();
        assert_eq!(issue.message, expected);
        assert_eq!(issue.layer, Some(id));
        assert!(issue.bounds.is_some());
    }
    history
        .apply(&mut arena, doc::set(id, picture::DRAFT, true))
        .unwrap();
    scan(&mut report, &arena, None);
    assert!(report.finding().is_none());
}

#[test]
fn missing_glyphs_and_unavailable_links_are_reviewable_without_changing_art() {
    let (mut arena, mut history, pages) = book(2);
    let mut text = lettering::Lettering::new([180., 230.], [20; 3]);
    text.content = "A\u{10ffff}".to_owned();
    let layer = lettering::text_layer(&text, 600, 780).unwrap();
    let id = layer.id();
    let spawn = doc::landed(&arena, pages[0], None, layer);
    history.apply(&mut arena, spawn).unwrap();
    let source = doc::layers(&arena, pages[1]).last().unwrap().id;
    let (paste, linked) = doc::linked::paste(&arena, pages[0], None, source).unwrap();
    history.apply(&mut arena, paste).unwrap();
    let mut report = Preflight::new(&arena, pages[0], true);
    scan(&mut report, &arena, None);
    assert_eq!(report.finding().unwrap().layer, Some(id));
    assert_eq!(report.page().findings.len(), 1);
    history
        .apply(
            &mut arena,
            doc::set(linked, doc::linked::SOURCE, EntityId::new()),
        )
        .unwrap();
    let before = arena.revision();
    scan(&mut report, &arena, None);
    let findings = &report.page().findings;
    assert!(findings.iter().any(|f| f.layer == Some(linked)));
    assert_eq!(arena.revision(), before);
    history
        .apply(&mut arena, doc::set(linked, picture::VISIBLE, false))
        .unwrap();
    scan(&mut report, &arena, None);
    assert_eq!(report.page().findings.len(), 1);
}
