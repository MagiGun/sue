//! Six storyboard cards on each sheet. The shared PDF writer asks for
//! one raster at a time, including the heading at the top of each page.

use super::*;
use sue_io::pdf::{PdfBookmark, PdfDocument, PdfItem, PdfPage, write_pdf_from};
use sue_type::raster::{Justify, TextSpec, TextStyle, caret_slots, draw_text};

pub(super) const CARDS: usize = 6;

struct Tile {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

impl Tile {
    fn new(width: u32, height: u32) -> Self {
        Self {
            pixels: vec![255; width as usize * height as usize * 4],
            width,
            height,
        }
    }

    fn finish(self) -> Result<RasterTile2D, String> {
        RasterTile2D::from_bytes(self.width, self.height, PixelFormat::Rgba8, self.pixels)
            .map_err(|_| unavailable())
    }

    fn picture(&mut self, arena: &Arena, frame: Frame) -> Result<(), String> {
        let (pixels, [width, height]) = frame
            .render(arena, [self.width - 24, 260])
            .ok_or_else(unavailable)?;
        let stride = self.width as usize * 4;
        for row in self.pixels.chunks_exact_mut(stride).skip(44).take(268) {
            for slot in row[32..stride - 32].as_chunks_mut::<4>().0 {
                slot.copy_from_slice(&[234, 237, 242, 255])
            }
        }
        let x = (self.width - width) / 2;
        let y = 48 + (260 - height) / 2;
        for (i, row) in pixels.chunks_exact(width as usize * 4).enumerate() {
            let start = (y as usize + i) * stride + x as usize * 4;
            self.pixels[start..start + row.len()].copy_from_slice(row);
        }
        Ok(())
    }

    /// Fit by the same font metrics that draw the text. Long notes have
    /// an excerpt on paper and their full text in the PDF bookmark.
    fn text(&mut self, text: &str, y: f32, size: f32, lines: usize, bold: bool) {
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut rest = normalized.as_str();
        for row in 0..lines {
            if rest.is_empty() {
                break;
            }
            let spec = TextSpec {
                text: rest,
                font: "",
                size,
                rgb: if bold { [22, 45, 72] } else { [41, 58, 82] },
                at: [12.0, y + row as f32 * size * 1.3],
                center: false,
                vertical: false,
                tracking: 0.0,
                leading: 1.0,
                justify: Justify::Start,
                path: &[],
                ruby: &[],
                style: TextStyle {
                    bold,
                    ..Default::default()
                },
            };
            let slots = caret_slots(&spec);
            let overflow = slots
                .iter()
                .find(|slot| slot.top[0] > self.width as f32 - 12.0 - size);
            let Some(limit) = overflow else {
                draw_text(&mut self.pixels, self.width, self.height, &spec);
                break;
            };
            let end = rest
                .char_indices()
                .nth(limit.index.saturating_sub(1).max(1))
                .map_or(rest.len(), |(i, _)| i);
            let prefix = &rest[..end];
            let break_at = prefix
                .rfind(' ')
                .filter(|&it| it > prefix.len() / 2)
                .unwrap_or(end);
            let line = if row + 1 == lines {
                format!("{}...", rest[..break_at].trim_end())
            } else {
                rest[..break_at].to_owned()
            };
            draw_text(
                &mut self.pixels,
                self.width,
                self.height,
                &TextSpec {
                    text: &line,
                    ..spec
                },
            );
            rest = rest[break_at..].trim_start();
        }
    }
}

fn card(arena: &Arena, board: &Board, i: usize) -> Result<RasterTile2D, String> {
    let panel = &board.panels[i];
    let source = &board.sources()[board.source(i).ok_or_else(unavailable)?];
    let mut tile = Tile::new(552, 444);
    tile.picture(arena, board.frame(i, 0).ok_or_else(unavailable)?)?;
    tile.text(
        &format!("{:02}. {}", i + 1, panel.title),
        6.0,
        23.0,
        1,
        true,
    );
    let timing = tr!(
        "board-print-time",
        count = panel.duration,
        seconds = format!("{:.2}", f64::from(panel.duration) / board.rate().as_f64()),
        first = panel.first + 1,
        last = panel.last + 1,
        name = source.name.clone()
    );
    tile.text(&timing, 318.0, 17.0, 1, true);
    tile.text(&panel.notes, 348.0, 17.0, 4, false);
    tile.finish()
}

fn heading(board: &Board, name: &str, page: usize, pages: usize) -> Result<RasterTile2D, String> {
    let mut tile = Tile::new(1128, 46);
    let title = tr!(
        "board-print-heading",
        page = page + 1,
        total = pages,
        seconds = format!("{:.2}", f64::from(board.frames()) / board.rate().as_f64()),
        name = name.to_owned()
    );
    tile.text(&title, 4.0, 25.0, 1, true);
    tile.finish()
}

pub(super) fn pdf(
    arena: &Arena,
    board: &Board,
    steps: Steps<'_>,
    out: &mut dyn std::io::Write,
) -> Result<usize, String> {
    board.validate()?;
    if board.panels.is_empty() {
        return Err(tr!("board-empty"));
    }
    let name = arena
        .get_by_id(board.picture())
        .map_err(|_| unavailable())?
        .name();
    let mut doc = PdfDocument {
        title: tr!("board-document", name = name.to_owned()),
        ..Default::default()
    };
    for (index, panel) in board.panels.iter().enumerate() {
        let page = index / CARDS;
        let slot = index % CARDS;
        let base = page * (CARDS + 1);
        if slot == 0 {
            doc.pages.push(PdfPage {
                size: [612.0, 792.0],
                items: vec![PdfItem::Image {
                    image: base,
                    rect: [24.0, 13.0, 564.0, 23.0],
                }],
            });
        }
        let x = 24.0 + 288.0 * (slot % 2) as f32;
        let y = 46.0 + 244.0 * (slot / 2) as f32;
        doc.pages[page].items.push(PdfItem::Rect {
            rect: [x - 0.7, y - 0.7, 277.4, 223.4],
            color: [185, 197, 211],
        });
        doc.pages[page].items.push(PdfItem::Image {
            image: base + slot + 1,
            rect: [x, y, 276.0, 222.0],
        });
        let notes = panel.notes.split_whitespace().collect::<Vec<_>>().join(" ");
        let title = format!("{}. {}  {}", index + 1, panel.title, notes);
        doc.bookmarks.push(PdfBookmark {
            title: title.trim_end().to_owned(),
            level: 1,
            page,
            y,
        });
    }
    let count = doc.pages.len() + board.panels.len();
    write_pdf_from(
        &doc,
        count,
        &[],
        None,
        |image| {
            steps.go_on()?;
            steps.part(image, count, 0.96);
            let page = image / (CARDS + 1);
            let slot = image % (CARDS + 1);
            if slot == 0 {
                heading(board, name, page, doc.pages.len())
            } else {
                card(arena, board, page * CARDS + slot - 1)
            }
        },
        out,
    )
}
