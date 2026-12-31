use super::*;
use crate::doc::NewPicture;
use sue_core::ReversibleTransaction;
use sue_core::txn::SetProperty;

fn book() -> Publication {
    let mut arena = Arena::new();
    let spec = NewPicture {
        width: 288,
        height: 432,
        dpi: 144.,
        ..NewPicture::default()
    };
    let (mut edit, story, pages) = story::create(&spec, 2, "Mixed", false).unwrap();
    edit.apply(&mut arena).unwrap();
    SetProperty::new(pages[1], picture::DPI, 72.0)
        .apply(&mut arena)
        .unwrap();
    SetProperty::new(story, story::FOLIO, true)
        .apply(&mut arena)
        .unwrap();
    Publication {
        arena,
        pages,
        metadata: PictureBook::default(),
        format: Format::Pdf,
        press: Vec::new(),
    }
}

#[test]
fn mixed_dpi_and_folios_are_consistent_in_books_and_print_jobs() {
    let mut job = book();
    let mut bytes = Vec::new();
    let written = job.write(&mut bytes, Steps::NOW).unwrap();
    assert_eq!(written, bytes.len());
    let raw = String::from_utf8_lossy(&bytes);
    assert!(raw.contains("/MediaBox [0 0 144 216]"));
    assert!(raw.contains("/MediaBox [0 0 288 432]"));
    assert_eq!(raw.matches("/TrimBox").count(), 2);
    assert_eq!(raw.matches("/BleedBox").count(), 2);
    assert_eq!(raw.matches("/Type /Page ").count(), 2);

    let settings = PrintSettings {
        size: 1,
        ..PrintSettings::default()
    };
    for (n, &page) in job.pages.iter().enumerate() {
        let spec = PageSpec::read(&job.arena, page).unwrap();
        let (layout, trim) = spec.lay_out(Some(&settings), n);
        assert!(trim.is_none());
        let PdfItem::Image { rect, .. } = layout.items[0] else {
            panic!()
        };
        assert_eq!(rect[2], if n == 0 { 144. } else { 288. });
        // A blank page has no black pixels except its printed folio.
        let flat = flatten(&job.arena, page, n).unwrap();
        assert!(
            flat.bytes()
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 200)
        );
    }
    job.format = Format::Print(settings);
    let mut printed = Vec::new();
    job.write(&mut printed, Steps::NOW).unwrap();
    let raw = String::from_utf8_lossy(&printed);
    assert!(!raw.contains("/TrimBox"));
    assert_eq!(raw.matches("/Type /Page ").count(), 2);
}

#[test]
fn a_booklet_prints_two_pages_to_a_side() {
    let mut job = book();
    let settings = PrintSettings {
        all_pages: true,
        booklet: true,
        ..PrintSettings::default()
    };
    // Two pages: the front has the first alone on the right.
    let front = job.booklet_side(&settings, [None, Some(0)]).unwrap();
    let [PdfItem::Image { image: 0, rect }] = front.items[..] else {
        panic!("{:?}", front.items)
    };
    assert!(front.size[0] > front.size[1]);
    assert!(rect[0] > front.size[0] / 2.0);
    job.format = Format::Print(settings);
    let mut printed = Vec::new();
    job.write(&mut printed, Steps::NOW).unwrap();
    let raw = String::from_utf8_lossy(&printed);
    assert_eq!(
        raw.matches("/Type /Page ").count(),
        2,
        "both sides of a sheet"
    );
    assert!(raw.contains("/MediaBox [0 0 841.89"), "A4 on its side");
}

#[test]
fn a_missing_page_preserves_the_previous_destination_on_failure() {
    let dir = std::env::temp_dir().join(format!("sue-page-test-{}", EntityId::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("previous");
    std::fs::write(&path, b"keep").unwrap();
    for format in [
        Format::Pdf,
        Format::Print(PrintSettings::default()),
        Format::Epub,
    ] {
        let mut job = book();
        job.pages[1] = EntityId::NIL;
        job.format = format;
        let error = job.publish(&path, Steps::NOW).unwrap_err();
        assert!(error.contains('2'), "{error}");
        assert_eq!(std::fs::read(&path).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn lettering_can_be_searched_in_a_pdf_and_read_aloud_in_an_e_book() {
    let mut job = book();
    let page = job.pages[0];
    let mut order = job.arena.relations().next_order(page, sue_core::CHILD);
    // Lower words first, a layer that is hidden and a draft.
    for (words, y, hide) in [
        ("See you!", 300.0, None),
        ("Good\nmorning", 20.0, None),
        ("secret", 200.0, Some((picture::VISIBLE, false))),
        ("later", 250.0, Some((picture::DRAFT, true))),
    ] {
        let mut lettering = crate::lettering::Lettering::new([30.0, y], [0, 0, 0]);
        lettering.content = words.to_owned();
        let layer = crate::lettering::text_layer(&lettering, 288, 432).unwrap();
        let id = layer.id();
        sue_core::txn::SpawnEntity::new(layer)
            .with_relation(
                sue_core::Relation::new(page, sue_core::CHILD, id).ordered(order.clone()),
            )
            .apply(&mut job.arena)
            .unwrap();
        order = sue_core::OrderKey::between(Some(&order), None);
        if let Some((key, value)) = hide {
            SetProperty::new(id, key, value)
                .apply(&mut job.arena)
                .unwrap();
        }
    }
    let words = job.words(page);
    let said: Vec<Vec<&str>> = words
        .iter()
        .map(|text| text.iter().map(|line| line.text.as_str()).collect())
        .collect();
    assert_eq!(said, [vec!["Good", "morning"], vec!["See you!"]]);

    let write = |job: &Publication| {
        let mut bytes = Vec::new();
        job.write(&mut bytes, Steps::NOW).unwrap();
        bytes
    };
    let raw = write(&job);
    assert!(String::from_utf8_lossy(&raw).contains("/Subtype /Type3"));
    if let Some(folder) = std::env::var_os("SUE_WORDS_OUT") {
        std::fs::write(Path::new(&folder).join("words.pdf"), &raw).unwrap();
    }

    job.format = Format::Epub;
    let files = sue_io::zip::read_zip(&write(&job)).unwrap();
    let file = |name: &str| {
        let (_, bytes) = files.iter().find(|(own, _)| own == name).unwrap();
        String::from_utf8_lossy(bytes).into_owned()
    };
    assert!(file("OEBPS/page-0001.xhtml").contains("alt=\"Page 1: Good morning See you!\""));
    assert!(file("OEBPS/page-0002.xhtml").contains("alt=\"Page 2\""));

    // On paper nobody searches.
    job.format = Format::Print(PrintSettings::default());
    assert!(!String::from_utf8_lossy(&write(&job)).contains("Type3"));
}
