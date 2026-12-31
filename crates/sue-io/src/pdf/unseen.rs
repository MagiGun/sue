//! Words that a picture on the page shows already, laid over it unseen: a
//! reader finds, marks, copies and speaks them, and the page looks as it
//! did.
//!
//! No font file is embedded for them. Their fonts are Type 3 fonts whose
//! one glyph is empty, with a map from their 256 places to what each
//! stands for. The glyph is half as wide as it is high, as letters are:
//! xpdf and poppler guess the size of such a font from its widths and
//! take lines of wide letters for one line.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{Objects, PdfItem, PdfPage, deflate, number};

/// How many characters one of the fonts has places for.
const PLACES: usize = 256;
/// How wide a letter is, in ems.
const WIDE: f32 = 0.5;
/// How much of a line's height its letters take; the rest is above and
/// below them, so the lines of a text do not touch.
const TALL: f32 = 0.8;

/// One line of words, for [`PdfItem::Unseen`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfWords {
    /// What it says.
    pub text: String,
    /// Where its foot begins, in points from the page's top left. A column
    /// runs down, with its foot at the left.
    pub from: [f32; 2],
    /// Where its foot ends.
    pub to: [f32; 2],
    /// How high the line is, in points.
    pub size: f32,
}

/// The characters the unseen words of a document use, and their fonts.
pub(super) struct Unseen {
    chars: Vec<char>,
    fonts: Vec<usize>,
}

impl Unseen {
    /// Writes the fonts for the unseen words on `pages`; none without any.
    pub fn new(pages: &[PdfPage], objects: &mut Objects<'_>) -> Self {
        let mut chars = BTreeSet::new();
        for item in pages.iter().flat_map(|page| &page.items) {
            if let PdfItem::Unseen(words) = item {
                chars.extend(words.text.chars());
            }
        }
        let chars: Vec<char> = chars.into_iter().collect();
        let mut fonts = Vec::new();
        if !chars.is_empty() {
            let glyph = objects.reserve();
            objects.stream(glyph, "", b"500 0 0 0 500 1000 d1");
            fonts.extend(chars.chunks(PLACES).map(|own| font(own, glyph, objects)));
        }
        Self { chars, fonts }
    }

    /// The fonts, for a page's resources.
    pub fn resources(&self) -> String {
        let mut out = String::new();
        for (index, id) in self.fonts.iter().enumerate() {
            let _ = write!(out, " /U{index} {id} 0 R");
        }
        out
    }

    /// `words` on a page `height` points high, stretched to reach from
    /// where they begin to where they end.
    pub fn show(&self, words: &PdfWords, height: f32) -> String {
        let across = words.to[0] - words.from[0];
        let up = words.from[1] - words.to[1];
        let long = across.hypot(up);
        let count = words.text.chars().count();
        let size = words.size * TALL;
        let natural = size * WIDE * count as f32;
        if !(long.is_finite() && long > 0.01 && natural.is_finite() && natural > 0.01) {
            return String::new();
        }
        let (cos, sin) = (across / long, up / long);
        let foot = (words.size - size) / 2.0;
        let mut out = format!(
            "q BT 3 Tr {} Tz {} {} {} {} {} {} Tm",
            number(long / natural * 100.0),
            number(cos),
            number(sin),
            number(-sin),
            number(cos),
            number(words.from[0] - sin * foot),
            number(height - words.from[1] + cos * foot)
        );
        let mut open = None;
        for ch in words.text.chars() {
            let Ok(place) = self.chars.binary_search(&ch) else {
                continue;
            };
            let (font, code) = (place / PLACES, place % PLACES);
            if open != Some(font) {
                if open.is_some() {
                    out.push_str("> Tj");
                }
                let _ = write!(out, " /U{font} {} Tf <", number(size));
                open = Some(font);
            }
            let _ = write!(out, "{code:02X}");
        }
        out.push_str("> Tj ET Q\n");
        out
    }
}

/// Writes the font for `chars`, at most [`PLACES`] of them, whose every
/// glyph is `glyph`.
fn font(chars: &[char], glyph: usize, objects: &mut Objects<'_>) -> usize {
    let mut map = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    let places: Vec<(usize, &char)> = chars.iter().enumerate().collect();
    for part in places.chunks(100) {
        let _ = writeln!(map, "{} beginbfchar", part.len());
        for (code, ch) in part {
            let _ = write!(map, "<{code:02X}> <");
            for unit in ch.encode_utf16(&mut [0; 2]) {
                let _ = write!(map, "{unit:04X}");
            }
            map.push_str(">\n");
        }
        map.push_str("endbfchar\n");
    }
    map.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let to_unicode = objects.reserve();
    objects.stream(to_unicode, "/Filter /FlateDecode", &deflate(map.as_bytes()));
    let id = objects.reserve();
    objects.put(
        id,
        &format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 500 1000] /FontMatrix [0.001 0 0 0.001 0 0] /CharProcs << /unseen {glyph} 0 R >> /Encoding << /Type /Encoding /Differences [0{}] >> /FirstChar 0 /LastChar {} /Widths [{} ] /Resources << >> /ToUnicode {to_unicode} 0 R >>",
            " /unseen".repeat(chars.len()),
            chars.len().saturating_sub(1),
            " 500".repeat(chars.len())
        ),
    );
    id
}

#[cfg(test)]
mod tests {
    use super::super::{PdfDocument, PdfItem, PdfPage, write_pdf};
    use super::*;

    fn page(words: Vec<PdfWords>) -> PdfDocument {
        PdfDocument {
            pages: vec![PdfPage {
                size: [300.0, 400.0],
                items: words.into_iter().map(PdfItem::Unseen).collect(),
            }],
            ..PdfDocument::default()
        }
    }

    /// What the streams of `pdf` say, unpacked.
    fn streams(pdf: &[u8]) -> Vec<String> {
        let find = |from: usize, what: &[u8]| {
            pdf[from..]
                .windows(what.len())
                .position(|part| part == what)
                .map(|at| from + at)
        };
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(start) = find(at, b"\nstream\n").map(|at| at + 8) {
            let end = find(start, b"\nendstream").unwrap();
            let bytes = &pdf[start..end];
            let plain = miniz_oxide::inflate::decompress_to_vec_zlib(bytes)
                .unwrap_or_else(|_| bytes.to_vec());
            out.push(String::from_utf8_lossy(&plain).into_owned());
            at = end;
        }
        out
    }

    #[test]
    fn unseen_words_lie_where_the_picture_shows_them() {
        let pdf = write_pdf(&page(vec![
            // Four letters 16 high and 8 wide, stretched to 40.
            PdfWords {
                text: "Hey!".to_owned(),
                from: [100.0, 50.0],
                to: [140.0, 50.0],
                size: 20.0,
            },
            // A column: down the page, its foot at the left.
            PdfWords {
                text: "はい".to_owned(),
                from: [200.0, 80.0],
                to: [200.0, 120.0],
                size: 20.0,
            },
        ]))
        .unwrap();
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Subtype /Type3").count(), 1);
        assert!(text.contains("/Font << /U0 "));
        let streams = streams(&pdf);
        let map = streams.iter().find(|text| text.contains("bfchar")).unwrap();
        for unit in ["<0048>", "<0021>", "<306F>", "<3044>"] {
            assert!(map.contains(unit), "{unit}: {map}");
        }
        let shown = streams.last().unwrap();
        assert!(shown.contains("3 Tr 125 Tz 1 0 0 1 100 352 Tm"), "{shown}");
        assert!(shown.contains("250 Tz 0 -1 1 0 202 320 Tm"), "{shown}");
    }

    #[test]
    fn many_characters_take_several_fonts_and_none_take_no_font() {
        let words: String = (0x4E00..0x4E00 + 300)
            .filter_map(char::from_u32)
            .chain(['\u{1F600}'])
            .collect();
        let pdf = write_pdf(&page(vec![PdfWords {
            text: words,
            from: [0.0, 20.0],
            to: [300.0, 20.0],
            size: 10.0,
        }]))
        .unwrap();
        let text = String::from_utf8_lossy(&pdf);
        assert_eq!(text.matches("/Subtype /Type3").count(), 2);
        // Outside the first 65536 characters it takes two units.
        assert!(streams(&pdf).iter().any(|text| text.contains("<D83DDE00>")));

        // A line without a length is left out.
        let flat = PdfWords {
            text: "gone".to_owned(),
            size: 10.0,
            ..PdfWords::default()
        };
        assert!(
            !streams(&write_pdf(&page(vec![flat])).unwrap())
                .concat()
                .contains("Tj")
        );
        let none = write_pdf(&page(Vec::new())).unwrap();
        assert!(!String::from_utf8_lossy(&none).contains("Type3"));
    }
}
