//! Export All Pages (Clip Studio Paint EX's Batch export): which pages of
//! the story, as what, and how each file is named. The dialog asks, the
//! save dialog says where, and the pages are written in the background,
//! one at a time.
//!
//! A file is numbered by the page of the book it holds, so a part of a
//! book written again takes the same names. Two pages combined count as
//! two: `Name-004-005.png` in one file, `Name-004.png` and `Name-005.png`
//! in two.

use std::path::{Path, PathBuf};

use egui::Ui;
use sue_core::{Arena, EntityId, RasterTile2D, ReversibleTransaction};
use sue_io::ForPress;
use sue_io::press::Separation;
use sue_wm::export::{PictureSettings, SizeMode, format_name, picture_rows};
use sue_wm::ui::{Space, dropdown, form_grid, number_field, segmented};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use super::publishing::flatten;
use crate::comps::{self, Comp};
use crate::dialogs::{Dialog, Outcome, bare, note};
use crate::studio::exports::{Done, Staged, Steps, What};
use crate::studio::{SuePaint, me_id};
use crate::{doc, story};

/// The formats that keep the layers, after the pictures: the name people
/// read and the extension.
const LAYERED: [(&str, &str); 2] = [
    ("photoshop-document", "psd"),
    ("photoshop-big-document", "psb"),
];

/// Which layer comps are written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Comps {
    /// None: each page as it is shown now.
    #[default]
    Shown,
    /// Every one, each in a folder with its name.
    Every,
    /// The one with this name.
    One(String),
}

/// What Export All Pages writes, kept until Sue closes.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PageExport {
    /// One of [`LAYERED`], else the picture format of `picture`.
    layered: Option<usize>,
    /// The first and last page of the book, counted from 1; `None` for
    /// all of them.
    range: Option<[usize; 2]>,
    /// Up to the trim line, without the bleed.
    trim: bool,
    /// Two pages combined as two files.
    split: bool,
    comps: Comps,
    /// Pages that lack the layer comp are left out.
    only_with: bool,
    /// The picture format, its size, colors and quality.
    picture: PictureSettings,
}

impl PageExport {
    /// Every page whole, as PNG.
    pub(crate) fn new(rice: &sue_rice::RiceSchema) -> Self {
        Self {
            layered: None,
            range: None,
            trim: false,
            split: false,
            comps: Comps::Shown,
            only_with: false,
            picture: PictureSettings::from_rice(rice),
        }
    }

    fn extension(&self) -> &'static str {
        self.layered
            .and_then(|index| LAYERED.get(index))
            .map_or_else(|| self.picture.extension(), |(_, extension)| extension)
    }

    /// Chooses the format of `extension`; `false` when it is none of them.
    fn choose_format(&mut self, extension: &str) -> bool {
        let layered = LAYERED.iter().position(|(_, known)| *known == extension);
        let known = layered.is_some() || self.picture.choose_format(extension);
        if known {
            self.layered = layered;
        }
        known
    }
}

/// The story as the export needs it.
#[derive(Clone, Debug)]
struct Book {
    pages: Vec<EntityId>,
    /// See [`story::numbers`].
    numbers: Vec<[usize; 2]>,
    /// The layer comps of each page, by the names files get.
    comps: Vec<Vec<(String, Comp)>>,
    right_bound: bool,
}

/// One rendering of a page and the files it goes to.
#[derive(Debug, PartialEq)]
struct Work {
    /// The page, by its index in the story.
    index: usize,
    comp: Option<Comp>,
    /// The half of two pages combined (0 the left one), or the whole.
    files: Vec<(Option<usize>, PathBuf)>,
}

impl Book {
    fn read(arena: &Arena, story: EntityId) -> Self {
        let pages = story::pages(arena, story);
        let comps = pages
            .iter()
            .map(|page| {
                let mut named: Vec<(String, Comp)> = Vec::new();
                for comp in comps::read(arena, *page) {
                    // Two of the same name on one page are both written.
                    let same = named
                        .iter()
                        .filter(|(_, known)| known.name == comp.name)
                        .count();
                    let name = match same {
                        0 => comp.name.clone(),
                        more => format!("{} {}", comp.name, more + 1),
                    };
                    named.push((name, comp));
                }
                named
            })
            .collect();
        Self {
            numbers: story::numbers(arena, &pages),
            comps,
            right_bound: story::bound_right(arena, story),
            pages,
        }
    }

    /// How many pages the book has.
    fn total(&self) -> usize {
        self.numbers.last().map_or(0, |[_, last]| *last)
    }

    /// The names of its layer comps, each once.
    fn comp_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for (name, _) in self.comps.iter().flatten() {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    /// Everything to write for `settings`, as `stem` files with
    /// `extension` in `dir`.
    fn plan(&self, settings: &PageExport, dir: &Path, stem: &str, extension: &str) -> Vec<Work> {
        let names = self.comp_names();
        // Each comp to write and the folder it goes to.
        let sets: Vec<(Option<&String>, PathBuf)> = match &settings.comps {
            Comps::One(name) if names.contains(name) => vec![(Some(name), dir.to_owned())],
            Comps::Every if !names.is_empty() => names
                .iter()
                .zip(folder_names(&names))
                .map(|(name, folder)| (Some(name), dir.join(folder)))
                .collect(),
            _ => vec![(None, dir.to_owned())],
        };
        let [from, to] = settings.range.unwrap_or([1, usize::MAX]);
        let (from, to) = (from.min(to), from.max(to));
        let split = settings.split && settings.layered.is_none();
        let mut out = Vec::new();
        for (index, [first, last]) in self.numbers.iter().copied().enumerate() {
            if last < from || first > to {
                continue;
            }
            for (name, folder) in &sets {
                let comp = name.and_then(|name| {
                    let known = self.comps[index].iter().find(|(known, _)| known == name);
                    known.map(|(_, comp)| comp.clone())
                });
                if name.is_some() && comp.is_none() && settings.only_with {
                    continue;
                }
                let file = |number: String| folder.join(format!("{stem}-{number}.{extension}"));
                let files = if first == last {
                    vec![(None, file(format!("{first:03}")))]
                } else if split {
                    // The earlier page is on the side of the binding.
                    let halves = if self.right_bound { [1, 0] } else { [0, 1] };
                    [first, last]
                        .into_iter()
                        .zip(halves)
                        .filter(|(number, _)| (from..=to).contains(number))
                        .map(|(number, half)| (Some(half), file(format!("{number:03}"))))
                        .collect()
                } else {
                    vec![(None, file(format!("{first:03}-{last:03}")))]
                };
                out.push(Work { index, comp, files });
            }
        }
        out
    }
}

/// Folder names for layer comps called `names`: no two the same, not even
/// where large and small letters are.
fn folder_names(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let safe: String = name
            .chars()
            .map(|ch| {
                if r#"\/:*?"<>|"#.contains(ch) || ch.is_control() {
                    '_'
                } else {
                    ch
                }
            })
            .collect();
        let safe = safe.trim().trim_end_matches(['.', ' ']);
        let safe = if safe.is_empty() { "_" } else { safe };
        let mut folder = safe.to_owned();
        let mut number = 2;
        while out
            .iter()
            .any(|taken| taken.to_lowercase() == folder.to_lowercase())
        {
            folder = format!("{safe} {number}");
            number += 1;
        }
        out.push(folder);
    }
    out
}

/// The part of a page `size` pixels large that is written: `half` of two
/// pages combined or all of it, up to the `trim` line when there is one.
/// Left, top, width and height.
pub(super) fn area(size: [u32; 2], half: Option<usize>, trim: Option<[f32; 4]>) -> [u32; 4] {
    let [width, height] = size;
    let across = if half.is_some() { width / 2 } else { width };
    let left = match half {
        Some(1) => width - across,
        _ => 0,
    };
    let [l, t, r, b] = trim.map_or([0, 0, 0, 0], |[l, t, r, b]| {
        [l, t, width as f32 - r, height as f32 - b].map(|edge| edge.round().max(0.0) as u32)
    });
    [
        left + l.min(across / 2),
        t.min(height / 2),
        across.saturating_sub(l + r).max(1),
        height.saturating_sub(t + b).max(1),
    ]
}

/// `flat` cut to `area`.
pub(super) fn cut(
    flat: &RasterTile2D,
    [left, top, width, height]: [u32; 4],
) -> Option<RasterTile2D> {
    if [left, top, width, height] == [0, 0, flat.width(), flat.height()] {
        return Some(flat.clone());
    }
    doc::shifted(flat, [width, height], [-i64::from(left), -i64::from(top)])
}

/// The export under way: a snapshot of the project, with its pixels
/// shared, and what to write from it.
struct Job {
    arena: Arena,
    pages: Vec<EntityId>,
    numbers: Vec<[usize; 2]>,
    settings: PageExport,
    work: Vec<Work>,
    /// The inks of each page, where it is written in CMYK.
    press: Vec<Option<ForPress>>,
    separations: Vec<Option<Separation>>,
}

impl Job {
    /// Writes everything and counts the files, the first of them at
    /// `first`; they appear together when the last is made.
    fn write(&mut self, first: &Path, steps: Steps<'_>) -> Result<usize, String> {
        let mut pending = Staged::default();
        for at in 0..self.work.len() {
            steps.go_on()?;
            steps.part(at, self.work.len(), 0.97);
            let folder = self.work[at]
                .files
                .first()
                .and_then(|(_, path)| path.parent());
            if let Some(folder) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
                pending.folder(folder)?;
            }
            self.page(at, &mut pending)?;
        }
        pending.finish(first, steps)
    }

    /// Makes the files of one rendering, its layer comp shown meanwhile.
    fn page(&mut self, at: usize, pending: &mut Staged) -> Result<(), String> {
        let Work { index, comp, files } = &self.work[at];
        let page = self.pages[*index];
        let mut shown = comp
            .as_ref()
            .map(|comp| comps::apply(&self.arena, page, comp, &comp.name));
        if let Some(edit) = &mut shown {
            edit.apply(&mut self.arena)
                .map_err(|error| error.to_string())?;
        }
        let made = self.files(*index, files, pending);
        if let Some(edit) = &mut shown {
            edit.revert(&mut self.arena)
                .map_err(|error| error.to_string())?;
        }
        made
    }

    fn files(
        &self,
        index: usize,
        files: &[(Option<usize>, PathBuf)],
        pending: &mut Staged,
    ) -> Result<(), String> {
        let page = self.pages[index];
        let refused = |error: String| {
            tr!(
                "cannot-export-page",
                value = story::number_text(self.numbers[index]),
                error = crate::why(&error)
            )
        };
        if let Some(kind) = self.settings.layered {
            let press = self.separations[index].as_ref();
            let big = LAYERED[kind].1 == "psb";
            let (bytes, _) =
                crate::psd_io::encode_at(&self.arena, page, big, None, press).map_err(refused)?;
            return files
                .iter()
                .try_for_each(|(_, path)| pending.write(path, &bytes));
        }
        let flat = flatten(&self.arena, page, index)?;
        let trim = story::borders(&self.arena, page)
            .filter(|_| self.settings.trim)
            .map(|borders| borders.trim);
        for (half, path) in files {
            let part = area([flat.width(), flat.height()], *half, trim);
            let part = cut(&flat, part).ok_or_else(|| refused(tr!("page-cannot-be-cut")))?;
            let mut picture = self.settings.picture.clone();
            if half.is_none() && self.numbers[index][0] != self.numbers[index][1] {
                spread_size(&mut picture);
            }
            let bytes = picture
                .export(&part, self.press[index].as_ref())
                .map_err(refused)?;
            pending.write(path, &bytes)?;
        }
        Ok(())
    }
}

/// A width asked for is one page's: two pages combined are twice as wide,
/// so they come out as tall as the others.
fn spread_size(picture: &mut PictureSettings) {
    if matches!(
        picture.size,
        SizeMode::Width | SizeMode::Fit | SizeMode::Exact
    ) {
        picture.width *= 2.0;
    }
}

/// The rows that choose the pages of a book of `total`: all, or from one
/// to another.
pub(super) fn range_rows(
    form: &mut sue_wm::ui::FormGrid<'_, '_>,
    salt: &str,
    range: &mut Option<[usize; 2]>,
    total: usize,
    theme: &Theme,
) {
    if total < 2 {
        return;
    }
    form.row(&bare(tr!("pages")), |ui| {
        let options = [tr!("all"), tr!("export-pages-range")];
        let chosen = Some(usize::from(range.is_some()));
        let shown = segmented(salt, &options, chosen).show(ui, theme);
        if let Some(picked) = shown.picked {
            *range = (picked == 1).then_some([1, total]);
        }
    });
    let Some(range) = range else {
        return;
    };
    let rows = [
        ("from", tr!("export-pages-from")),
        ("to", tr!("export-pages-to")),
    ];
    for ((end, label), value) in rows.into_iter().zip(range) {
        form.row(&label, |ui| {
            let mut number = *value as f64;
            number_field((salt, end), &mut number)
                .range(1.0..=total as f64)
                .label(&label)
                .show(ui, theme);
            *value = number.round() as usize;
        });
    }
}

/// The Export All Pages dialog.
#[derive(Clone, Debug)]
pub(crate) struct ExportPages {
    settings: PageExport,
    book: Book,
    /// What the files are called to begin with: the story's name.
    name: String,
    /// The comps there are, and whether every page has the chosen one.
    comps: Vec<String>,
    /// A page is cut when it is printed.
    bleed: bool,
    /// The size of its first single page and its trim line.
    size: Option<([u32; 2], Option<[f32; 4]>)>,
}

impl ExportPages {
    pub(crate) fn new(arena: &Arena, story: EntityId, mut settings: PageExport) -> Self {
        let book = Book::read(arena, story);
        let comps = book.comp_names();
        // What was chosen for another story may not be in this one.
        settings.range = None;
        if matches!(&settings.comps, Comps::One(name) if !comps.contains(name)) {
            settings.comps = Comps::Shown;
        }
        let trim = |page: EntityId| story::borders(arena, page).map(|borders| borders.trim);
        let size_of = |page: EntityId| {
            let entity = arena.get_by_id(page).ok()?;
            sue_model::picture::size(entity)
        };
        let single = book
            .pages
            .iter()
            .zip(&book.numbers)
            .find(|(_, [first, last])| first == last)
            .map(|(page, _)| *page);
        Self {
            name: arena
                .get_by_id(story)
                .map_or_else(|_| tr!("story"), |entity| entity.name().to_owned()),
            bleed: book
                .pages
                .iter()
                .any(|page| trim(*page).is_some_and(|[left, ..]| left > 0.0)),
            size: single.and_then(|page| Some((size_of(page)?, trim(page)))),
            comps,
            book,
            settings,
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let layered = self.settings.layered.is_some();
        form_grid(ui, "sue-paint-export-pages", theme, |form| {
            let label = tr!("file-format");
            form.row(&label, |ui| {
                let pictures = sue_io::PICTURE_SAVE_TYPES.len();
                let names: Vec<String> = (0..pictures)
                    .map(format_name)
                    .chain(LAYERED.map(|(name, _)| sue_lang::text("paint", name)))
                    .collect();
                let settings = &mut self.settings;
                let mut chosen = settings
                    .layered
                    .map_or(settings.picture.format, |kind| pictures + kind);
                if dropdown("export-pages-format", &mut chosen, &names)
                    .label(&label)
                    .show(ui, theme)
                    .changed()
                {
                    settings.layered = chosen.checked_sub(pictures);
                    if settings.layered.is_none() {
                        settings.picture.format = chosen;
                    }
                }
            });
            let total = self.book.total();
            range_rows(
                form,
                "export-pages-range",
                &mut self.settings.range,
                total,
                theme,
            );
            if self.bleed && !layered {
                form.row(&tr!("export-pages-area"), |ui| {
                    let options = [tr!("export-pages-whole"), tr!("export-pages-trim")];
                    let chosen = Some(usize::from(self.settings.trim));
                    let shown = segmented("export-pages-area", &options, chosen).show(ui, theme);
                    if let Some(picked) = shown.picked {
                        self.settings.trim = picked == 1;
                    }
                });
            }
            let spreads = self.book.total() > self.book.pages.len();
            if spreads && !layered {
                form.row(&tr!("page-manager-spreads"), |ui| {
                    let options = [tr!("export-pages-one-file"), tr!("export-pages-two-files")];
                    let chosen = Some(usize::from(self.settings.split));
                    let shown = segmented("export-pages-split", &options, chosen).show(ui, theme);
                    if let Some(picked) = shown.picked {
                        self.settings.split = picked == 1;
                    }
                });
            }
            if !self.comps.is_empty() {
                self.comp_rows(form, theme);
            }
            if !layered {
                let trim = |trim: Option<[f32; 4]>| trim.filter(|_| self.settings.trim);
                let source = self.size.map(|(size, line)| {
                    let [_, _, width, height] = area(size, None, trim(line));
                    (width, height)
                });
                picture_rows(form, theme, &mut self.settings.picture, source);
            }
        });
        ui.add_space(theme.space(Space::P8));
        if layered {
            note(ui, &tr!("export-pages-layered"), theme);
        }
        let extension = self.settings.extension();
        let work = self
            .book
            .plan(&self.settings, Path::new(""), &self.name, extension);
        let files = || work.iter().flat_map(|work| &work.files);
        let count = files().count();
        let name = |path: Option<&(Option<usize>, PathBuf)>| {
            path.map_or_else(String::new, |(_, path)| {
                path.to_string_lossy().replace('\\', "/")
            })
        };
        if count == 0 {
            note(ui, &tr!("export-pages-none"), theme);
            return Outcome::Invalid;
        }
        let text = tr!(
            "export-pages-files",
            count = count,
            first = name(files().next()),
            last = name(files().last())
        );
        note(ui, &text, theme);
        Outcome::Open
    }

    fn comp_rows(&mut self, form: &mut sue_wm::ui::FormGrid<'_, '_>, theme: &Theme) {
        let label = tr!("layer-comps");
        form.row(&label, |ui| {
            let names: Vec<String> = [tr!("export-pages-shown"), tr!("export-pages-every")]
                .into_iter()
                .chain(self.comps.iter().cloned())
                .collect();
            let mut chosen = match &self.settings.comps {
                Comps::Shown => 0,
                Comps::Every => 1,
                Comps::One(name) => self
                    .comps
                    .iter()
                    .position(|known| known == name)
                    .map_or(0, |index| index + 2),
            };
            if dropdown("export-pages-comps", &mut chosen, &names)
                .label(&label)
                .show(ui, theme)
                .changed()
            {
                self.settings.comps = match chosen {
                    0 => Comps::Shown,
                    1 => Comps::Every,
                    more => Comps::One(self.comps[more - 2].clone()),
                };
            }
        });
        let has = |page: &Vec<(String, Comp)>, name: &String| page.iter().any(|(n, _)| n == name);
        let missing = |name: &String| self.book.comps.iter().any(|page| !has(page, name));
        let asks = match &self.settings.comps {
            Comps::Shown => false,
            Comps::Every => self.comps.iter().any(missing),
            Comps::One(name) => missing(name),
        };
        if asks {
            form.row(&tr!("export-pages-without"), |ui| {
                let options = [tr!("export-pages-shown"), tr!("export-pages-leave-out")];
                let chosen = Some(usize::from(self.settings.only_with));
                let shown = segmented("export-pages-without", &options, chosen).show(ui, theme);
                if let Some(picked) = shown.picked {
                    self.settings.only_with = picked == 1;
                }
            });
        }
    }
}

impl SuePaint {
    /// Asks which pages of the story to export, and as what.
    pub(crate) fn ask_export_pages(&mut self, cx: &mut AppletContext<'_>) {
        let Some((story, _, _)) = self.story_here(&cx.world.arena) else {
            cx.fail(tr!("export-all-pages-works-story"));
            return;
        };
        let settings = self
            .page_export
            .clone()
            .unwrap_or_else(|| PageExport::new(cx.rice()));
        let form = ExportPages::new(&cx.world.arena, story, settings);
        self.dialog = Some(Dialog::ExportPages(Box::new(form)));
    }

    /// Keeps what was chosen and asks where the files go.
    pub(crate) fn export_pages_ok(&mut self, cx: &mut AppletContext<'_>, form: ExportPages) {
        let extension = form.settings.extension();
        let kind = form.settings.layered.map_or_else(
            || {
                let (name, extensions) = sue_io::PICTURE_SAVE_TYPES[form.settings.picture.format];
                FileType::new(name, extensions)
            },
            |kind| FileType::new(&sue_lang::text("paint", LAYERED[kind].0), &[extension]),
        );
        self.page_export = Some(form.settings);
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(me_id()),
                "story-pages",
                &tr!("export-all-pages"),
                &format!("{}.{extension}", form.name),
            )
            .types(vec![kind])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Writes the pages of the current story next to `path`, numbered
    /// (`Name-001.png`, `Name-002.png`), in the format of its extension
    /// and as Export All Pages was last told.
    pub(crate) fn export_pages(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((story, _, _)) = self.story_here(&cx.world.arena) else {
            return;
        };
        let mut settings = self
            .page_export
            .clone()
            .unwrap_or_else(|| PageExport::new(cx.rice()));
        let mut extension = path.extension().map_or_else(String::new, |extension| {
            extension.to_string_lossy().to_ascii_lowercase()
        });
        if !settings.choose_format(&extension) {
            settings.extension().clone_into(&mut extension);
        }
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("page-2"), |s| s.to_string_lossy().into_owned());
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let arena = cx.world.arena.clone();
        let book = Book::read(&arena, story);
        let work = book.plan(&settings, &dir, &stem, &extension);
        let Some((_, first)) = work.first().and_then(|work| work.files.first()).cloned() else {
            cx.fail(tr!("export-pages-none"));
            return;
        };
        let proof = &self.proof_settings;
        let mut job = Job {
            press: book
                .pages
                .iter()
                .map(|&page| proof.for_press(&arena, page))
                .collect(),
            separations: book
                .pages
                .iter()
                .map(|&page| proof.output(&arena, page))
                .collect(),
            pages: book.pages,
            numbers: book.numbers,
            arena,
            settings,
            work,
        };
        let start = first.clone();
        self.run_export(cx, What::Sequence, &first, move |steps| {
            Ok(Done {
                files: job.write(&start, steps)?,
                ..Done::default()
            })
        });
    }
}

#[cfg(test)]
mod tests;
