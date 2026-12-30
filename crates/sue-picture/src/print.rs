//! Printing: pages laid on paper as File, Print Settings says, written as
//! a PDF the system's viewer prints (File, Print).

use sue_core::RasterTile2D;
use sue_io::pdf::{PdfDocument, PdfItem, PdfPage, write_pdf_with_pages};
use sue_io::press::PressProfile;

/// Paper sizes: name, width and height in millimeters (portrait).
pub const PAPERS: [(&str, f32, f32); 8] = [
    ("A3", 297.0, 420.0),
    ("A4", 210.0, 297.0),
    ("A5", 148.0, 210.0),
    ("B4 (JIS)", 257.0, 364.0),
    ("B5 (JIS)", 182.0, 257.0),
    ("Letter", 215.9, 279.4),
    ("Legal", 215.9, 355.6),
    ("Tabloid", 279.4, 431.8),
];

/// How pictures go on paper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrintSettings {
    /// Which of [`PAPERS`].
    pub paper: usize,
    /// 0 turns the paper to suit the picture, 1 portrait, 2 landscape.
    pub orientation: u8,
    /// 0 fits the page, 1 prints at the picture's resolution (print
    /// size), 2 at `percent` of print size.
    pub size: u8,
    /// The scale for `size` 2, in percent.
    pub percent: f32,
    /// The margin all round, in millimeters.
    pub margin: f32,
    /// Every page of a story, not only the one shown.
    pub all_pages: bool,
    /// Every page of a story as a booklet: two pages to a side of a sheet
    /// on its side, in the order that reads right once the sheets are
    /// printed on both sides, stacked and folded ([`booklet`]).
    pub booklet: bool,
}

impl PrintSettings {
    /// Whether pages go two to a side.
    #[must_use]
    pub fn folded(&self) -> bool {
        self.all_pages && self.booklet
    }
}

/// The pages (counted from 0) at the left and the right of each side of a
/// booklet's sheets, front then back, for `count` pages; `None` stays
/// blank, at the end of the book. `bound_right` for a book read from right
/// to left.
#[must_use]
pub fn booklet(count: usize, bound_right: bool) -> Vec<[Option<usize>; 2]> {
    let places = count.next_multiple_of(4);
    (0..places / 2)
        .map(|side| {
            // The outermost sheet holds the first and the last pages; a
            // front has the earlier one on the right, a back on the left.
            let (early, late) = (side, places - 1 - side);
            let early_left = (side % 2 == 1) != bound_right;
            let pair = if early_left {
                [early, late]
            } else {
                [late, early]
            };
            pair.map(|page| (page < count).then_some(page))
        })
        .collect()
}

impl Default for PrintSettings {
    fn default() -> Self {
        Self {
            paper: 1,
            orientation: 0,
            size: 0,
            percent: 100.0,
            margin: 10.0,
            all_pages: false,
            booklet: false,
        }
    }
}

/// Points in a millimeter.
const POINTS_PER_MM: f32 = 72.0 / 25.4;

/// The paper (in points) and where on it (`[x, y, width, height]` from
/// the top left, in points) a picture of `pixels` at `dpi` prints: for a
/// booklet, on the left half of its side ([`on_the_right`] moves it over).
#[must_use]
pub fn place(settings: &PrintSettings, pixels: [u32; 2], dpi: f32) -> ([f32; 2], [f32; 4]) {
    let (_, w, h) = PAPERS[settings.paper.min(PAPERS.len() - 1)];
    let picture_wide = pixels[0] > pixels[1];
    let landscape = match settings.orientation {
        1 => false,
        2 => true,
        _ => picture_wide,
    };
    let paper = if landscape || settings.folded() {
        [h * POINTS_PER_MM, w * POINTS_PER_MM]
    } else {
        [w * POINTS_PER_MM, h * POINTS_PER_MM]
    };
    let part = if settings.folded() {
        [paper[0] / 2.0, paper[1]]
    } else {
        paper
    };
    let margin = (settings.margin.max(0.0) * POINTS_PER_MM).min(part[0].min(part[1]) / 2.0 - 1.0);
    let room = [part[0] - 2.0 * margin, part[1] - 2.0 * margin];
    let natural = [
        pixels[0] as f32 * 72.0 / dpi.max(1.0),
        pixels[1] as f32 * 72.0 / dpi.max(1.0),
    ];
    let scale = match settings.size {
        1 => 1.0,
        2 => settings.percent.max(1.0) / 100.0,
        _ => (room[0] / natural[0].max(1e-3)).min(room[1] / natural[1].max(1e-3)),
    };
    let size = [natural[0] * scale, natural[1] * scale];
    let rect = [
        (part[0] - size[0]) / 2.0,
        (part[1] - size[1]) / 2.0,
        size[0],
        size[1],
    ];
    (paper, rect)
}

/// `rect` of [`place`] on the right half of a booklet's `paper`.
#[must_use]
pub fn on_the_right(paper: [f32; 2], [x, y, width, height]: [f32; 4]) -> [f32; 4] {
    [x + paper[0] / 2.0, y, width, height]
}

/// `pages` (straight RGBA8, at `dpi`) as a PDF ready to print, one page
/// each on paper as `settings` says.
///
/// # Errors
/// If a page has no pixels or the PDF will not write.
pub fn pdf(
    settings: &PrintSettings,
    pages: &[RasterTile2D],
    dpi: f32,
    title: &str,
) -> Result<Vec<u8>, String> {
    pdf_with_profile(settings, pages, dpi, title, None)
}

/// Lays out print pages as [`pdf`] does, optionally sending their
/// white-backed RGB pictures through a press profile.
///
/// # Errors
/// If the page format, press separation or PDF writing fails.
pub fn pdf_with_profile(
    settings: &PrintSettings,
    pages: &[RasterTile2D],
    dpi: f32,
    title: &str,
    press: Option<&PressProfile>,
) -> Result<Vec<u8>, String> {
    let mut doc = PdfDocument {
        title: title.to_owned(),
        ..PdfDocument::default()
    };
    for (image, page) in pages.iter().enumerate() {
        if page.format() != sue_core::PixelFormat::Rgba8 || page.bytes().is_none() {
            return Err(tr!("pages-are-8-bit-rgba"));
        }
        let (paper, rect) = place(settings, [page.width(), page.height()], dpi);
        doc.pages.push(PdfPage {
            size: paper,
            items: vec![PdfItem::Image { image, rect }],
        });
    }
    if doc.pages.is_empty() {
        return Err(tr!("there-is-nothing-to-print"));
    }
    write_pdf_with_pages(&doc, pages, press)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_booklet_reads_in_order_once_folded() {
        // Two sheets of an eight page book: 8 1, 2 7, 6 3, 4 5.
        let sides: Vec<[usize; 2]> = booklet(8, false)
            .iter()
            .map(|side| side.map(|page| page.unwrap() + 1))
            .collect();
        assert_eq!(sides, [[8, 1], [2, 7], [6, 3], [4, 5]]);
        // Read from right to left, every side is the other way round.
        let right: Vec<[usize; 2]> = booklet(8, true)
            .iter()
            .map(|side| side.map(|page| page.unwrap() + 1))
            .collect();
        assert_eq!(right, [[1, 8], [7, 2], [3, 6], [5, 4]]);
        // Six pages leave the last two places blank.
        assert_eq!(booklet(6, false)[0], [None, Some(0)]);
        assert_eq!(booklet(6, false)[1], [Some(1), None]);
        assert!(booklet(0, false).is_empty());
        // Each half of A4 on its side holds an A5 page.
        let settings = PrintSettings {
            all_pages: true,
            booklet: true,
            margin: 0.0,
            ..PrintSettings::default()
        };
        let (paper, rect) = place(&settings, [1480, 2100], 254.0);
        assert!(paper[0] > paper[1]);
        assert!(rect[0] >= -0.01 && rect[0] + rect[2] <= paper[0] / 2.0 + 0.01);
        let right = on_the_right(paper, rect);
        assert!(right[0] >= paper[0] / 2.0 - 0.01 && right[0] + right[2] <= paper[0] + 0.01);
    }

    #[test]
    fn pictures_fit_print_at_size_and_turn_the_paper() {
        let a4 = PrintSettings::default();
        assert!(!a4.all_pages);
        // A tall picture fits A4 portrait inside the margins.
        let (paper, rect) = place(&a4, [1000, 2000], 300.0);
        assert!((paper[0] - 210.0 * POINTS_PER_MM).abs() < 0.01);
        let margin = 10.0 * POINTS_PER_MM;
        assert!(
            (rect[3] - (paper[1] - 2.0 * margin)).abs() < 0.01,
            "as tall as the room"
        );
        // A wide one turns the paper.
        let (paper, _) = place(&a4, [2000, 1000], 300.0);
        assert!(paper[0] > paper[1]);
        // Print size: 300 pixels at 300 dpi is one inch.
        let actual = PrintSettings { size: 1, ..a4 };
        let (_, rect) = place(&actual, [300, 600], 300.0);
        assert!((rect[2] - 72.0).abs() < 0.01 && (rect[3] - 144.0).abs() < 0.01);
        let half = PrintSettings {
            size: 2,
            percent: 50.0,
            ..a4
        };
        assert!((place(&half, [300, 600], 300.0).1[2] - 36.0).abs() < 0.01);
        // The PDF has a page per picture.
        let page =
            RasterTile2D::from_bytes(2, 2, sue_core::PixelFormat::Rgba8, vec![0; 16]).unwrap();
        let bytes = pdf(&a4, &[page.clone(), page], 72.0, "Print").unwrap();
        assert!(bytes.starts_with(b"%PDF"));
        assert_eq!(
            String::from_utf8_lossy(&bytes)
                .matches("/Type /Page ")
                .count(),
            2
        );
        assert!(pdf(&a4, &[], 72.0, "Print").is_err());
    }
}
