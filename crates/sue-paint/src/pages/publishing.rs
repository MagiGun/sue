//! One snapshot of the project for the whole export, with pixel buffers
//! shared until edited. Load and flatten just one page per encoder call.

use std::path::Path;
use sue_core::{Arena, EntityId, RasterTile2D, Value};
use sue_io::pdf::{PdfBookmark, PdfDocument, PdfItem, PdfPage, write_pdf_from};
use sue_io::press::Separation;
use sue_io::publish::{PictureBook, picture_epub_from};
use sue_model::picture;
use sue_wm::AppletContext;

use crate::composite::RenderOptions;
use crate::print::{self, PrintSettings};
use crate::story;
use crate::studio::SuePaint;
use crate::studio::exports::{self, Done, Staged, Steps, What};

#[derive(Clone, Copy, Debug)]
pub(crate) struct PageSpec {
    pub pixels: [u32; 2],
    pub dpi: f32,
    pub trim: Option<[f32; 4]>,
}

impl PageSpec {
    pub(crate) fn read(arena: &Arena, id: EntityId) -> Option<Self> {
        let page = arena.get_by_id(id).ok()?;
        let pixels = picture::size(page)?;
        let dpi = page
            .property(picture::DPI)
            .and_then(Value::as_f64)
            .unwrap_or(72.0) as f32;
        if pixels.contains(&0) || !dpi.is_finite() || dpi <= 0.0 {
            return None;
        }
        let trim = story::borders(arena, id).map(|b| b.trim);
        Some(Self { pixels, dpi, trim })
    }

    fn lay_out(self, print: Option<&PrintSettings>, index: usize) -> (PdfPage, Option<[f32; 4]>) {
        let (size, rect, trim) = if let Some(settings) = print {
            let (paper, rect) = print::place(settings, self.pixels, self.dpi);
            (paper, rect, None)
        } else {
            let points = 72.0 / self.dpi;
            let size = self.pixels.map(|v| v as f32 * points);
            let trim = self.trim.map(|area| area.map(|v| v * points));
            (size, [0., 0., size[0], size[1]], trim)
        };
        (
            PdfPage {
                size,
                items: vec![PdfItem::Image { image: index, rect }],
            },
            trim,
        )
    }
}

fn missing(index: usize) -> String {
    tr!("publishing-page-unavailable", page = index + 1)
}

fn flatten(arena: &Arena, page: EntityId, index: usize) -> Result<RasterTile2D, String> {
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let mut flat =
        crate::nodes::flatten(arena, page, options, None).ok_or_else(|| missing(index))?;
    story::draw_folio(arena, page, &mut flat);
    Ok(flat)
}

/// A user's print margins and orientation belong only to printing.
/// Export PDF retains the physical dimensions of each original page.
enum Format {
    Print(PrintSettings),
    Pdf,
    Epub,
}

struct Publication {
    arena: Arena,
    pages: Vec<EntityId>,
    metadata: PictureBook,
    format: Format,
    /// The separation of each page, for a PDF in CMYK.
    press: Vec<Separation>,
}

impl Publication {
    fn write(&self, out: &mut dyn std::io::Write, steps: Steps<'_>) -> Result<usize, String> {
        let count = self.pages.len();
        if count == 0 {
            return Err(tr!("there-is-nothing-to-print"));
        }
        let render = |index: usize| {
            steps.go_on()?;
            steps.part(index, count, 0.97);
            let flat = flatten(&self.arena, self.pages[index], index)?;
            steps.go_on()?;
            Ok(flat)
        };
        let settings = match &self.format {
            Format::Epub => return picture_epub_from(&self.metadata, 90, count, render, out),
            Format::Pdf => None,
            Format::Print(settings) => Some(settings),
        };
        let mut document = PdfDocument {
            title: self.metadata.title.clone(),
            author: self.metadata.author.clone(),
            ..PdfDocument::default()
        };
        if let Some(settings) = settings.filter(|settings| settings.folded()) {
            for side in print::booklet(count, self.metadata.right_to_left) {
                steps.go_on()?;
                document.pages.push(self.booklet_side(settings, side)?);
            }
            return write_pdf_from(&document, count, &[], &self.press, render, out);
        }
        let mut trims = Vec::with_capacity(count);
        for (index, &id) in self.pages.iter().enumerate() {
            steps.go_on()?;
            let spec = PageSpec::read(&self.arena, id).ok_or_else(|| missing(index))?;
            let (page, trim) = spec.lay_out(settings, index);
            document.pages.push(page);
            trims.push(trim);
            if settings.is_none() {
                document.bookmarks.push(PdfBookmark {
                    title: tr!("publishing-bookmark", page = index + 1),
                    level: 1,
                    page: index,
                    y: 0.,
                });
            }
        }
        write_pdf_from(&document, count, &trims, &self.press, render, out)
    }

    /// One side of a booklet's sheet: two pages beside each other, or one
    /// and a blank.
    fn booklet_side(
        &self,
        settings: &PrintSettings,
        side: [Option<usize>; 2],
    ) -> Result<PdfPage, String> {
        // The paper is the same whatever is on it.
        let mut out = PdfPage {
            size: print::place(settings, [1, 1], 72.0).0,
            items: Vec::new(),
        };
        for (right, index) in side.into_iter().enumerate() {
            let Some(index) = index else {
                continue;
            };
            let spec =
                PageSpec::read(&self.arena, self.pages[index]).ok_or_else(|| missing(index))?;
            let (paper, mut rect) = print::place(settings, spec.pixels, spec.dpi);
            if right == 1 {
                rect = print::on_the_right(paper, rect);
            }
            out.items.push(PdfItem::Image { image: index, rect });
        }
        Ok(out)
    }

    fn publish(self, path: &Path, steps: Steps<'_>) -> Result<Done, String> {
        let mut bytes = 0;
        sue_platform::write_atomic_with(path, |out| {
            bytes = self.write(out, steps).map_err(std::io::Error::other)?;
            steps.set(0.99);
            exports::before_writing(path, steps).map_err(std::io::Error::other)
        })
        .map_err(|e| e.to_string())?;
        Ok(Done {
            frames: self.pages.len(),
            bytes,
            files: 1,
        })
    }
}

impl SuePaint {
    fn start_publication(&mut self, cx: &mut AppletContext<'_>, path: &Path, format: Format) {
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        let story = story::story_of(arena, picture);
        let ids = match (story, &format) {
            (_, Format::Print(settings)) if !settings.all_pages => vec![picture],
            (Some(book), _) => story::pages(arena, book),
            _ => vec![picture],
        };
        let root = story.unwrap_or(picture);
        let entity = arena.get_by_id(root).ok();
        let metadata = PictureBook {
            title: entity.map_or_else(|| tr!("book"), |e| e.name().to_owned()),
            author: entity
                .and_then(|e| e.property("story.author"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            language: "en".to_owned(),
            identifier: format!("urn:uuid:{root}"),
            right_to_left: story.is_some_and(|s| story::bound_right(arena, s)),
            ..PictureBook::default()
        };
        let what = if matches!(format, Format::Print(_)) {
            What::Print
        } else {
            What::Book
        };
        let press = ids
            .iter()
            .filter_map(|&page| self.proof_settings.output(arena, page))
            .collect();
        let job = Publication {
            arena: arena.clone(),
            pages: ids,
            metadata,
            format,
            press,
        };
        let to = path.to_owned();
        self.run_export(cx, what, path, move |steps| job.publish(&to, steps));
    }

    pub(crate) fn export_book(&mut self, cx: &mut AppletContext<'_>, path: &Path, epub: bool) {
        self.start_publication(cx, path, if epub { Format::Epub } else { Format::Pdf });
    }

    pub(crate) fn print_now(&mut self, cx: &mut AppletContext<'_>) {
        // What was ticked for a book does not reach a single picture.
        let pages = self
            .story_here(&cx.world.arena)
            .map_or(1, |(_, pages, _)| pages.len());
        let mut settings = self.print;
        settings.all_pages &= pages > 1;
        let folder = crate::colorsets::folder(cx)
            .map_or_else(std::env::temp_dir, |folder| folder.join("print"));
        let path = folder.join(format!("Sue-{}.pdf", EntityId::new()));
        self.start_publication(cx, &path, Format::Print(settings));
    }

    pub(crate) fn export_pages(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((_, pages, _)) = self.story_here(&cx.world.arena) else {
            return;
        };
        let extension = path.extension().map_or_else(
            || "png".to_owned(),
            |ext| ext.to_string_lossy().to_ascii_lowercase(),
        );
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("page-2"), |s| s.to_string_lossy().into_owned());
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let quality = cx
            .rice()
            .get_i64("io.jpeg_quality")
            .and_then(|v| u8::try_from(v).ok())
            .unwrap_or(90);
        let first = dir.join(format!("{stem}-001.{extension}"));
        let start = first.clone();
        let arena = cx.world.arena.clone();
        let press: Vec<_> = pages
            .iter()
            .map(|&page| self.proof_settings.for_press(&arena, page))
            .collect();
        self.run_export(cx, What::Sequence, &first, move |steps| {
            let mut pending = Staged::default();
            if !dir.as_os_str().is_empty() {
                pending.folder(&dir)?;
            }
            for (index, (&page, press)) in pages.iter().zip(&press).enumerate() {
                steps.go_on()?;
                steps.part(index, pages.len(), 0.97);
                let flat = flatten(&arena, page, index)?;
                let effort = crate::studio::JXL_EFFORT;
                let bytes = sue_io::encode_for(&flat, &extension, quality, effort, press.as_ref())
                    .map_err(|error| {
                        tr!(
                            "cannot-export-page",
                            value = index + 1,
                            error = crate::why(&error)
                        )
                    })?;
                let target = dir.join(format!("{stem}-{:03}.{extension}", index + 1));
                pending.write(&target, &bytes)?;
            }
            let files = pending.finish(&start, steps)?;
            Ok(Done {
                files,
                ..Done::default()
            })
        });
    }
}

#[cfg(test)]
mod tests;
