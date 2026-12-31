//! Fanzine Printing Data (Clip Studio Paint EX's Export fanzine printing
//! data): the pages of a story as a printer asks for them, every one of
//! the same size, with its bleed, alone on its sheet and in one kind of
//! ink. The dialog lists what a printer would send back.
//!
//! A page that has the size, bleed and resolution asked for is written
//! pixel for pixel. Any other is laid with its middle on the middle of
//! the sheet and made as large as fits the finish size, nothing cut that
//! lies inside it.

use std::path::{Path, PathBuf};

use egui::Ui;
use sue_core::{Arena, Depth, EntityId, PixelFormat, RasterTile2D};
use sue_io::pdf::{PdfDocument, PdfItem, PdfPage, write_pdf_from};
use sue_io::picture_ops::{Filter, resize};
use sue_io::press::Separation;
use sue_io::printing::{Ink, encode_print_png, encode_print_tiff};
use sue_io::{ForPress, encode_press_tiff};
use sue_wm::ui::{Space, dropdown, form_grid, number_field, segmented};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use super::batch::{area, cut, range_rows};
use super::publishing::{PageSpec, flatten};
use crate::dialogs::{Dialog, Outcome, Preflight, bare, note};
use crate::effects::Effects;
use crate::studio::exports::{self, Done, Staged, Steps, What};
use crate::studio::{SuePaint, me_id};
use crate::{doc, story};

/// The finish sizes to choose from: the name people read, and the width
/// and height in millimeters.
const FINISH: [(&str, [f64; 2]); 8] = [
    ("fanzine-size-a4", [210.0, 297.0]),
    ("fanzine-size-b5", [182.0, 257.0]),
    ("fanzine-size-a5", [148.0, 210.0]),
    ("fanzine-size-b6", [128.0, 182.0]),
    ("fanzine-size-a6", [105.0, 148.0]),
    ("fanzine-size-comic", [168.275, 260.35]),
    ("fanzine-size-letter", [215.9, 279.4]),
    ("fanzine-size-half", [139.7, 215.9]),
];

/// The bleed printers ask for at least, in millimeters.
const LEAST_BLEED: f64 = 3.0;
const MM: f64 = 25.4;

/// The finish size asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Finish {
    /// What the pages have.
    AsDrawn,
    /// One of [`FINISH`].
    Known(usize),
    /// Width and height in millimeters.
    Own([f64; 2]),
}

/// The ink every page is printed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Rgb,
    /// With the press profile chosen in Color Profile Preview Settings.
    Cmyk,
    Gray,
    Black,
}

impl Color {
    const fn ink(self) -> Ink {
        match self {
            Self::Rgb | Self::Cmyk => Ink::Color,
            Self::Gray => Ink::Gray,
            Self::Black => Ink::Black,
        }
    }

    /// The dots an inch below which a printer sends pages back.
    const fn least_dpi(self) -> f64 {
        match self {
            Self::Black => 600.0,
            _ => 300.0,
        }
    }
}

/// What the pages are written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Pdf,
    Png,
    Tiff,
}

impl Write {
    const ALL: [Self; 3] = [Self::Pdf, Self::Png, Self::Tiff];

    const fn extension(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Png => "png",
            Self::Tiff => "tiff",
        }
    }
}

/// What Fanzine Printing Data was last told for a story, kept until Sue
/// closes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PrintData {
    finish: Finish,
    /// Beyond the finish size on every side, in millimeters.
    bleed: f64,
    dpi: f64,
    color: Color,
    write: Write,
    /// The first page is a left one: the book opens to the right.
    right_bound: bool,
    /// The first and last page of the book, counted from 1; `None` for
    /// all of them.
    range: Option<[usize; 2]>,
}

/// One page of the printed book.
#[derive(Clone, Copy, Debug)]
struct Leaf {
    page: EntityId,
    /// Its place in the story, from 0.
    index: usize,
    /// The half of two pages combined it is (0 the left one).
    half: Option<usize>,
    /// The page of the book it is, from 1.
    number: usize,
    /// Its own pixels, without another page's beside it.
    size: [u32; 2],
    dpi: f64,
    /// Its bleed in pixels.
    bleed: f64,
}

impl Leaf {
    /// Its finished size in millimeters.
    fn finished(&self) -> [f64; 2] {
        self.size
            .map(|side| (f64::from(side) - 2.0 * self.bleed) * MM / self.dpi)
    }
}

/// How a page lies on its sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    /// The sheet, bleed and all, in pixels.
    sheet: [u32; 2],
    /// The page's size on it.
    size: [u32; 2],
    /// Its printed size against its own.
    scale: f64,
}

/// The pages of the book from `range`, each alone: of two pages combined
/// the one that is read first comes first.
fn leaves(
    arena: &Arena,
    pages: &[EntityId],
    right_bound: bool,
    range: Option<[usize; 2]>,
) -> Result<Vec<Leaf>, String> {
    let [from, to] = range.unwrap_or([1, usize::MAX]);
    let (from, to) = (from.min(to), from.max(to));
    let mut out = Vec::new();
    for (index, (&page, [first, last])) in
        pages.iter().zip(story::numbers(arena, pages)).enumerate()
    {
        let spec = PageSpec::read(arena, page)
            .ok_or_else(|| tr!("publishing-page-unavailable", page = first))?;
        let bleed = spec.trim.map_or(0.0, |[left, ..]| f64::from(left));
        let [width, height] = spec.pixels;
        let mut leaf = |half, number: usize, width| {
            if (from..=to).contains(&number) {
                out.push(Leaf {
                    page,
                    index,
                    half,
                    number,
                    size: [width, height],
                    dpi: f64::from(spec.dpi),
                    bleed,
                });
            }
        };
        if first == last {
            leaf(None, first, width);
        } else {
            let halves = if right_bound { [1, 0] } else { [0, 1] };
            for (half, number) in halves.into_iter().zip([first, last]) {
                leaf(Some(half), number, (width / 2).max(1));
            }
        }
    }
    Ok(out)
}

impl PrintData {
    /// What the pages have already, as one PDF in color.
    fn of(leaves: &[Leaf], right_bound: bool) -> Self {
        let first = leaves.first();
        let bleed = first.map_or(LEAST_BLEED, |leaf| leaf.bleed * MM / leaf.dpi);
        Self {
            finish: Finish::AsDrawn,
            bleed: if bleed > 0.0 {
                (bleed * 10.0).round() / 10.0
            } else {
                LEAST_BLEED
            },
            dpi: first.map_or(600.0, |leaf| leaf.dpi.round()),
            color: Color::Rgb,
            write: Write::Pdf,
            right_bound,
            range: None,
        }
    }

    /// The finish size in millimeters; `drawn` is the pages' own.
    fn finish(&self, drawn: [f64; 2]) -> [f64; 2] {
        match self.finish {
            Finish::AsDrawn => drawn,
            Finish::Known(index) => FINISH[index.min(FINISH.len() - 1)].1,
            Finish::Own(size) => size,
        }
    }

    /// The size of the sheet in pixels.
    fn sheet(&self, finish: [f64; 2]) -> [u32; 2] {
        finish
            .map(|side| (((side + 2.0 * self.bleed) * self.dpi / MM).round() as u32).max(1))
            .map(|side| side.min(doc::MAX_SIDE))
    }

    /// Where `leaf` lies on the sheet.
    fn place(&self, leaf: &Leaf, finish: [f64; 2]) -> Placed {
        let own = leaf.finished();
        // Sizes are kept in whole pixels: that much apart is the same.
        let near = 1.5 * MM / leaf.dpi;
        let same = own.iter().zip(finish).all(|(a, b)| (a - b).abs() <= near);
        let scale = if same {
            1.0
        } else {
            (finish[0] / own[0].max(0.01)).min(finish[1] / own[1].max(0.01))
        };
        let grown = scale * self.dpi / leaf.dpi;
        let sheet = self.sheet(finish);
        if (grown - 1.0).abs() < 1e-3 {
            let close = leaf.size.iter().zip(sheet).all(|(a, b)| a.abs_diff(b) <= 2);
            return Placed {
                sheet: if close { leaf.size } else { sheet },
                size: leaf.size,
                scale,
            };
        }
        Placed {
            sheet,
            size: leaf
                .size
                .map(|side| ((f64::from(side) * grown).round() as u32).clamp(1, doc::MAX_SIDE)),
            scale,
        }
    }

    /// What a printer would send back about `leaf`.
    fn look_at(&self, leaf: &Leaf, finish: [f64; 2], toned: bool) -> Vec<String> {
        let mut out = Vec::new();
        let placed = self.place(leaf, finish);
        let own = leaf.finished().map(|side| side * placed.scale);
        if own.iter().zip(finish).any(|(a, b)| b - a > 0.5) {
            out.push(tr!("fanzine-other-shape"));
        }
        let bleed = leaf.bleed * MM / leaf.dpi * placed.scale;
        if bleed + 0.1 < self.bleed {
            out.push(tr!(
                "fanzine-short-bleed",
                has = format!("{bleed:.1}"),
                asked = format!("{:.1}", self.bleed)
            ));
        }
        let real = (leaf.dpi / placed.scale).round();
        // The resolution of the files themselves is said once for all.
        if real < self.color.least_dpi() && self.dpi >= self.color.least_dpi() {
            out.push(tr!(
                "fanzine-low-page",
                dpi = real as u32,
                least = self.color.least_dpi() as u32
            ));
        }
        if toned && placed.size != leaf.size {
            out.push(tr!("fanzine-tones"));
        }
        out
    }
}

/// `true` when a visible layer of `page` is made of dots.
fn has_tones(arena: &Arena, page: EntityId, dpi: f64) -> bool {
    doc::layers(arena, page).iter().any(|info| {
        info.style.visible
            && arena
                .get_by_id(info.id)
                .is_ok_and(|entity| Effects::of(entity, dpi).tone.is_some())
    })
}

/// `found`, each thing once with the pages it is about, the pages of a
/// run as first and last.
fn gathered(found: Vec<([usize; 2], String)>) -> Vec<String> {
    let mut each: Vec<(String, Vec<[usize; 2]>)> = Vec::new();
    for ([first, last], text) in found {
        let at = each.iter().position(|(known, _)| *known == text);
        let runs = match at {
            Some(at) => &mut each[at].1,
            None => {
                each.push((text, Vec::new()));
                &mut each.last_mut().expect("just added").1
            }
        };
        match runs.last_mut() {
            Some(run) if first <= run[1] + 1 => run[1] = run[1].max(last),
            _ => runs.push([first, last]),
        }
    }
    each.into_iter()
        .map(|(text, runs)| {
            let one = runs.len() == 1 && runs[0][0] == runs[0][1];
            let pages: Vec<String> = runs.into_iter().map(story::number_text).collect();
            let pages = pages.join(", ");
            if one {
                tr!("fanzine-on-page", page = pages, text = text)
            } else {
                tr!("fanzine-on-pages", pages = pages, text = text)
            }
        })
        .collect()
}

/// The Fanzine Printing Data dialog.
#[derive(Clone, Debug)]
pub(crate) struct Fanzine {
    story: EntityId,
    data: PrintData,
    name: String,
    pages: Vec<EntityId>,
    /// How many pages the book has.
    total: usize,
    /// The finish size of its first page, in millimeters.
    drawn: [f64; 2],
    /// The press profile CMYK is written with, when one is loaded.
    press: Option<String>,
    /// Which pages are made of dots, by their place in the story.
    toned: Vec<bool>,
    /// The page numbers are shown.
    numbered: bool,
    /// Fonts, lettering and borders are looked at a little each frame.
    checks: Box<Preflight>,
}

impl Fanzine {
    fn new(
        arena: &Arena,
        story: EntityId,
        kept: Option<PrintData>,
        press: Option<String>,
    ) -> Result<Self, String> {
        let pages = story::pages(arena, story);
        let right_bound = story::bound_right(arena, story);
        let all = leaves(arena, &pages, right_bound, None)?;
        let first = all.first().ok_or_else(|| tr!("export-pages-none"))?;
        let mut data = kept.unwrap_or_else(|| PrintData::of(&all, right_bound));
        data.range = None;
        if press.is_none() && data.color == Color::Cmyk {
            data.color = Color::Rgb;
        }
        Ok(Self {
            story,
            data,
            name: arena
                .get_by_id(story)
                .map_or_else(|_| tr!("story"), |entity| entity.name().to_owned()),
            total: all.last().map_or(0, |leaf| leaf.number),
            drawn: first.finished(),
            press,
            toned: pages
                .iter()
                .map(|page| {
                    let dpi = PageSpec::read(arena, *page).map_or(72.0, |spec| spec.dpi);
                    has_tones(arena, *page, f64::from(dpi))
                })
                .collect(),
            numbered: story::Folio::of(arena, story).show,
            checks: Box::new(Preflight::new(arena, first.page, true)),
            pages,
        })
    }

    /// What a printer would send back, and whether every page was looked
    /// at.
    fn problems(&mut self, arena: &Arena) -> (Vec<String>, bool) {
        let data = self.data;
        let mut out = Vec::new();
        let Ok(leaves) = leaves(arena, &self.pages, data.right_bound, data.range) else {
            return (vec![tr!("export-pages-none")], true);
        };
        if data.range.is_none() && !leaves.len().is_multiple_of(4) {
            out.push(tr!(
                "fanzine-count",
                count = leaves.len(),
                next = leaves.len().next_multiple_of(4)
            ));
        }
        if data.bleed < LEAST_BLEED {
            out.push(tr!("fanzine-small-bleed"));
        }
        if data.dpi < data.color.least_dpi() {
            out.push(tr!(
                "fanzine-low",
                dpi = data.dpi as u32,
                least = data.color.least_dpi() as u32
            ));
        }
        if !self.numbered {
            out.push(tr!("fanzine-no-numbers"));
        }
        let finish = data.finish(self.drawn);
        let (listed, done) = self.checks.listed(arena);
        let mut found = Vec::new();
        for leaf in &leaves {
            let number = [leaf.number; 2];
            for text in data.look_at(leaf, finish, self.toned[leaf.index]) {
                found.push((number, text));
            }
            // Once for two pages combined.
            if leaf.half.is_none_or(|half| (half == 1) == data.right_bound) {
                let mine = listed
                    .iter()
                    .filter(|(page, _)| *page == leaf.page)
                    .map(|(_, text)| (number, text.clone()));
                found.extend(mine);
            }
        }
        out.extend(gathered(found));
        (out, done)
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, arena: &Arena, theme: &Theme) -> Outcome {
        form_grid(ui, "sue-paint-fanzine", theme, |form| {
            self.rows(form, theme)
        });
        ui.add_space(theme.space(Space::P8));
        let data = &self.data;
        let finish = data.finish(self.drawn);
        let [width, height] = data.sheet(finish);
        let sheet = tr!(
            "fanzine-sheet",
            width = format!("{:.1}", finish[0] + 2.0 * data.bleed),
            height = format!("{:.1}", finish[1] + 2.0 * data.bleed),
            across = width,
            down = height
        );
        note(ui, &sheet, theme);
        ui.add_space(theme.space(Space::P8));
        let (problems, done) = self.problems(arena);
        if !done {
            ui.ctx().request_repaint();
        }
        if problems.is_empty() {
            let text = if done {
                tr!("fanzine-fine")
            } else {
                tr!("fanzine-looking")
            };
            note(ui, &text, theme);
            return Outcome::Open;
        }
        ui.label(tr!("fanzine-problems"));
        egui::ScrollArea::vertical()
            .id_salt("fanzine-problems")
            .max_height(theme.space(Space::P32) * 5.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for problem in &problems {
                    ui.add(egui::Label::new(problem).wrap());
                }
            });
        Outcome::Open
    }

    fn rows(&mut self, form: &mut sue_wm::ui::FormGrid<'_, '_>, theme: &Theme) {
        self.size_rows(form, theme);
        let data = &mut self.data;
        for (id, label, value, range, unit, decimals) in [
            (
                "fanzine-bleed",
                bare(tr!("bleed")),
                &mut data.bleed,
                0.0..=20.0,
                tr!("mm"),
                1,
            ),
            (
                "fanzine-dpi",
                bare(tr!("resolution")),
                &mut data.dpi,
                72.0..=1200.0,
                tr!("dpi"),
                0,
            ),
        ] {
            form.row(&label, |ui| {
                number_field(id, value)
                    .range(range)
                    .decimals(decimals)
                    .suffix(&unit)
                    .label(&label)
                    .show(ui, theme);
            });
        }
        let label = tr!("fanzine-write");
        form.row(&label, |ui| {
            let names = [
                tr!("fanzine-one-pdf"),
                tr!("fanzine-png"),
                tr!("fanzine-tiff"),
            ];
            let mut chosen = Write::ALL
                .iter()
                .position(|write| *write == data.write)
                .unwrap_or(0);
            if dropdown("fanzine-write", &mut chosen, &names)
                .label(&label)
                .show(ui, theme)
                .changed()
            {
                data.write = Write::ALL[chosen];
            }
        });
        let mut colors = vec![
            (Color::Rgb, tr!("fanzine-color")),
            (Color::Gray, tr!("fanzine-gray")),
            (Color::Black, tr!("fanzine-black")),
        ];
        // PNG has no CMYK.
        if let Some(press) = self.press.as_ref().filter(|_| data.write != Write::Png) {
            colors.insert(1, (Color::Cmyk, tr!("fanzine-cmyk", name = press)));
        } else if data.color == Color::Cmyk {
            data.color = Color::Rgb;
        }
        let label = bare(tr!("color"));
        form.row(&label, |ui| {
            let names: Vec<String> = colors.iter().map(|(_, name)| name.clone()).collect();
            let mut chosen = colors
                .iter()
                .position(|(color, _)| *color == data.color)
                .unwrap_or(0);
            if dropdown("fanzine-color", &mut chosen, &names)
                .label(&label)
                .show(ui, theme)
                .changed()
            {
                data.color = colors[chosen].0;
            }
        });
        form.row(&bare(tr!("binding")), |ui| {
            let options = [tr!("fanzine-left"), tr!("fanzine-right")];
            let chosen = Some(usize::from(data.right_bound));
            let shown = segmented("fanzine-binding", &options, chosen).show(ui, theme);
            if let Some(picked) = shown.picked {
                data.right_bound = picked == 1;
            }
        });
        range_rows(form, "fanzine-range", &mut data.range, self.total, theme);
    }

    fn size_rows(&mut self, form: &mut sue_wm::ui::FormGrid<'_, '_>, theme: &Theme) {
        let label = tr!("fanzine-finish");
        let own = FINISH.len() + 1;
        form.row(&label, |ui| {
            let [width, height] = self.drawn.map(|side| format!("{side:.0}"));
            let mut names = vec![tr!("fanzine-as-drawn", width = width, height = height)];
            names.extend(FINISH.map(|(name, _)| sue_lang::text("paint", name)));
            names.push(tr!("fanzine-own"));
            let mut chosen = match self.data.finish {
                Finish::AsDrawn => 0,
                Finish::Known(index) => index + 1,
                Finish::Own(_) => own,
            };
            if dropdown("fanzine-finish", &mut chosen, &names)
                .label(&label)
                .show(ui, theme)
                .changed()
            {
                self.data.finish = match chosen {
                    0 => Finish::AsDrawn,
                    known if known < own => Finish::Known(known - 1),
                    _ => Finish::Own(self.data.finish(self.drawn).map(|side| side.round())),
                };
            }
        });
        let Finish::Own(size) = &mut self.data.finish else {
            return;
        };
        let rows = [
            ("fanzine-width", bare(tr!("width"))),
            ("fanzine-height", bare(tr!("height"))),
        ];
        for ((id, label), value) in rows.into_iter().zip(size) {
            form.row(&label, |ui| {
                number_field(id, value)
                    .range(30.0..=600.0)
                    .decimals(1)
                    .suffix(&tr!("mm"))
                    .label(&label)
                    .show(ui, theme);
            });
        }
    }
}

/// The export under way, from a snapshot of the project.
struct Job {
    arena: Arena,
    leaves: Vec<Leaf>,
    data: PrintData,
    finish: [f64; 2],
    /// The inks of each leaf, for CMYK.
    press: Vec<Separation>,
    title: String,
    author: String,
}

impl Job {
    /// The sheet of `leaf` out of its page `flat`.
    fn sheet(&self, leaf: &Leaf, flat: &RasterTile2D) -> Result<RasterTile2D, String> {
        let refused = || {
            tr!(
                "cannot-export-page",
                value = leaf.number,
                error = tr!("page-cannot-be-cut")
            )
        };
        let part =
            cut(flat, area([flat.width(), flat.height()], leaf.half, None)).ok_or_else(refused)?;
        let placed = self.data.place(leaf, self.finish);
        let part = if placed.size == leaf.size {
            part
        } else {
            let pixels = u8::read(&part).ok_or_else(refused)?;
            let [width, height] = placed.size;
            let pixels = resize(
                &pixels,
                (part.width(), part.height()),
                (width, height),
                Filter::Bicubic,
            );
            RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
                .map_err(|_| refused())?
        };
        if placed.sheet == placed.size {
            return Ok(part);
        }
        let [x, y] = [0, 1].map(|axis| {
            (i64::from(placed.sheet[axis]) - i64::from(placed.size[axis])).div_euclid(2)
        });
        doc::shifted(&part, placed.sheet, [x, y]).ok_or_else(refused)
    }

    /// The sheets one after another; a page combined from two is drawn
    /// once for both.
    fn sheets<'a>(
        &'a self,
        steps: Steps<'a>,
    ) -> impl FnMut(usize) -> Result<RasterTile2D, String> + 'a {
        let mut drawn: Option<(usize, RasterTile2D)> = None;
        move |at| {
            steps.go_on()?;
            steps.part(at, self.leaves.len(), 0.97);
            let leaf = &self.leaves[at];
            let flat = match drawn.take() {
                Some((index, flat)) if index == leaf.index => flat,
                _ => flatten(&self.arena, leaf.page, leaf.index)?,
            };
            let sheet = self.sheet(leaf, &flat);
            drawn = leaf.half.map(|_| (leaf.index, flat));
            sheet
        }
    }

    fn pdf(&self, out: &mut dyn std::io::Write, steps: Steps<'_>) -> Result<usize, String> {
        let points = 72.0 / self.data.dpi;
        let mut document = PdfDocument {
            title: self.title.clone(),
            author: self.author.clone(),
            ink: self.data.color.ink(),
            right_to_left: self.data.right_bound,
            ..PdfDocument::default()
        };
        let mut trims = Vec::with_capacity(self.leaves.len());
        for (index, leaf) in self.leaves.iter().enumerate() {
            let sheet = self.data.place(leaf, self.finish).sheet;
            let size = sheet.map(|side| (f64::from(side) * points) as f32);
            document.pages.push(PdfPage {
                size,
                items: vec![PdfItem::Image {
                    image: index,
                    rect: [0.0, 0.0, size[0], size[1]],
                }],
            });
            let bleed = ((self.data.bleed / MM * 72.0) as f32).min(size[0].min(size[1]) / 4.0);
            trims.push(Some([bleed, bleed, size[0] - bleed, size[1] - bleed]));
        }
        write_pdf_from(
            &document,
            self.leaves.len(),
            &trims,
            &self.press,
            self.sheets(steps),
            out,
        )
    }

    /// Writes everything; numbered files are called after `path`.
    fn write(&self, path: &Path, steps: Steps<'_>) -> Result<Done, String> {
        if self.data.write == Write::Pdf {
            let mut bytes = 0;
            sue_platform::write_atomic_with(path, |out| {
                bytes = self.pdf(out, steps).map_err(std::io::Error::other)?;
                steps.set(0.99);
                exports::before_writing(path, steps).map_err(std::io::Error::other)
            })
            .map_err(|error| error.to_string())?;
            return Ok(Done {
                frames: self.leaves.len(),
                bytes,
                files: 1,
            });
        }
        let mut pending = Staged::default();
        let mut sheets = self.sheets(steps);
        let (ink, dpi) = (self.data.color.ink(), self.data.dpi);
        for (at, leaf) in self.leaves.iter().enumerate() {
            let sheet = sheets(at)?;
            let bytes = match (self.data.write, self.press.get(at)) {
                (Write::Png, _) => encode_print_png(&sheet, ink, dpi),
                (_, Some(inks)) => encode_press_tiff(
                    &sheet,
                    &ForPress {
                        inks: inks.clone(),
                        dpi,
                    },
                ),
                _ => encode_print_tiff(&sheet, ink, dpi),
            }?;
            pending.write(&self.file(path, leaf), &bytes)?;
        }
        Ok(Done {
            files: pending.finish(&self.first(path), steps)?,
            ..Done::default()
        })
    }

    fn file(&self, path: &Path, leaf: &Leaf) -> PathBuf {
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("page-2"), |stem| stem.to_string_lossy().into_owned());
        path.with_file_name(format!(
            "{stem}-{:03}.{}",
            leaf.number,
            self.data.write.extension()
        ))
    }

    /// The first file written for `path`.
    fn first(&self, path: &Path) -> PathBuf {
        match self.leaves.first() {
            Some(leaf) if self.data.write != Write::Pdf => self.file(path, leaf),
            _ => path.with_extension(self.data.write.extension()),
        }
    }
}

impl SuePaint {
    /// Opens Fanzine Printing Data for the story in front.
    pub(crate) fn ask_fanzine(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some((story, _, _)) = self.story_here(arena) else {
            cx.fail(tr!("fanzine-needs-story"));
            return;
        };
        let kept = self
            .fanzine
            .filter(|(known, _)| *known == story)
            .map(|(_, data)| data);
        let press = self
            .proof_settings
            .active()
            .map(|_| self.proof_settings.name());
        match Fanzine::new(arena, story, kept, press) {
            Ok(form) => self.dialog = Some(Dialog::Fanzine(Box::new(form))),
            Err(error) => cx.fail(error),
        }
    }

    /// Keeps what was chosen and asks where the file goes.
    pub(crate) fn fanzine_ok(&mut self, cx: &mut AppletContext<'_>, form: Fanzine) {
        self.fanzine = Some((form.story, form.data));
        let extension = form.data.write.extension();
        let name = match form.data.write {
            Write::Pdf => tr!("fanzine-one-pdf"),
            Write::Png => tr!("fanzine-png"),
            Write::Tiff => tr!("fanzine-tiff"),
        };
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(me_id()),
                "story-fanzine",
                &tr!("fanzine-title"),
                &format!("{}.{extension}", form.name),
            )
            .types(vec![FileType::new(&name, &[extension])])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Writes the pages of the current story for a printer at `path`, as
    /// Fanzine Printing Data was last told.
    pub(crate) fn export_fanzine(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let arena = &cx.world.arena;
        let Some((story, pages, _)) = self.story_here(arena) else {
            return;
        };
        let right_bound = story::bound_right(arena, story);
        let made = leaves(arena, &pages, right_bound, None).and_then(|all| {
            let data = self
                .fanzine
                .filter(|(known, _)| *known == story)
                .map_or_else(|| PrintData::of(&all, right_bound), |(_, data)| data);
            let drawn = all.first().map_or([148.0, 210.0], Leaf::finished);
            let leaves = leaves(arena, &pages, data.right_bound, data.range)?;
            if leaves.is_empty() {
                return Err(tr!("export-pages-none"));
            }
            Ok((leaves, data, data.finish(drawn)))
        });
        let (leaves, data, finish) = match made {
            Ok(made) => made,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let press = if data.color == Color::Cmyk {
            leaves
                .iter()
                .filter_map(|leaf| {
                    let exact = crate::inks::exact(arena, leaf.page);
                    self.proof_settings.separation(&exact)
                })
                .collect()
        } else {
            Vec::new()
        };
        let entity = arena.get_by_id(story).ok();
        let job = Job {
            title: entity.map_or_else(|| tr!("book"), |entity| entity.name().to_owned()),
            author: entity
                .and_then(|entity| entity.property(story::AUTHOR))
                .and_then(sue_core::Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            arena: arena.clone(),
            leaves,
            data,
            finish,
            press,
        };
        let (what, first) = match data.write {
            Write::Pdf => (What::Book, path.to_owned()),
            _ => (What::Sequence, job.first(path)),
        };
        let to = path.to_owned();
        self.run_export(cx, what, &first, move |steps| job.write(&to, steps));
    }
}

#[cfg(test)]
mod tests;
