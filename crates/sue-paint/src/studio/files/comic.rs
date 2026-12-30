//! A Clip Studio story joins its original editable pages in one operation.
//! The loader only creates new entities. It cannot modify the open project.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use sue_core::txn::{Relate, SpawnEntity};
use sue_core::{
    CHILD, Entity, EntityId, JobContext, JobError, JobHandle, JobPool, OrderKey, Relation, Value,
};
use sue_io::clip::{ClipDocument, ClipLayer};
use sue_platform::fs;
use sue_wm::ui::{Answer, Dialog, Space, checkbox};
use sue_wm::{AppletContext, Theme};

use super::{SuePaint, file_name, has_extension, review};
use crate::{clip_io, doc, story};

const FILE_LIMIT: usize = 128 << 20;
const MAX_PAGES: usize = 120;
const RESIDENT_LIMIT: u64 = 1280 << 20;

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return Err(tr!("open-comic-heavy"));
    }
    let mut bytes = Vec::new();
    fs::open(path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != meta.len() {
        return Err(tr!("open-comic-changed"));
    }
    Ok(bytes)
}

fn failure(path: &Path, reason: impl ToString) -> String {
    tr!(
        "open-comic-error",
        file = file_name(path),
        reason = reason.to_string()
    )
}

fn pages(paths: Vec<PathBuf>) -> Result<(String, Vec<PathBuf>), String> {
    let first = paths.first().ok_or_else(|| tr!("open-comic-empty"))?;
    if paths.len() == 1 && has_extension(first, &["cmc"]) {
        let bytes = read(first, sue_io::cmc::MAX_BYTES).map_err(|e| failure(first, e))?;
        let names =
            sue_io::cmc::read(&bytes).map_err(|e| tr!("open-comic-index-error", reason = e))?;
        if names.len() > MAX_PAGES {
            return Err(tr!("open-comic-heavy"));
        }
        let pages = names
            .iter()
            .map(|n| fs::local_sibling(first, n).map_err(|e| failure(Path::new(n), e)))
            .collect::<Result<Vec<_>, _>>()?;
        let title = first
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        return Ok((title, pages));
    }
    let mut unique = std::collections::HashSet::new();
    if paths
        .iter()
        .any(|p| !has_extension(p, &["clip"]) || !unique.insert(p))
    {
        return Err(tr!("open-comic-mixed"));
    }
    // Keep the order returned by the picker. A .cmc uses its own order.
    Ok((tr!("story"), paths))
}

/// Sue's imported rasters may include content beyond the visible paper.
/// Count each before expansion, including masks, with checked arithmetic.
fn reserve(doc: &ClipDocument, budget: &mut u64) -> Result<(), String> {
    let error = || tr!("open-comic-heavy");
    let charge = |layer: &ClipLayer| -> Option<u64> {
        let size = layer
            .pixels
            .as_ref()
            .and_then(|p| p.size())
            .unwrap_or_default();
        let at = layer.pixels_at();
        let side = |i: usize, canvas: u32| {
            let end = at[i]
                .checked_add(i64::from(size[i]))?
                .max(i64::from(canvas));
            u64::try_from(end.checked_sub(at[i].min(0))?).ok()
        };
        let pixels = side(0, doc.width)?.checked_mul(side(1, doc.height)?)?;
        let mask = if let Some(m) = &layer.mask {
            let [w, h] = m.bitmap.size().unwrap_or_default();
            let pos = layer.mask_at().unwrap_or_default();
            let span = |i: usize, len: u32, canvas: u32| {
                let end = pos[i]
                    .checked_add(i64::from(len))?
                    .max(i64::from(canvas))
                    .max(at[i].checked_add(i64::from(size[i]))?);
                u64::try_from(end.checked_sub(pos[i].min(at[i]).min(0))?).ok()
            };
            span(0, w, doc.width)?.checked_mul(span(1, h, doc.height)?)?
        } else {
            0
        };
        let channels = if layer.is_paper() || layer.is_folder() {
            0
        } else {
            4
        };
        pixels.checked_mul(channels)?.checked_add(mask)
    };
    for (_, layer) in doc.paths() {
        *budget = budget
            .checked_sub(charge(layer).ok_or_else(error)?)
            .ok_or_else(error)?;
    }
    Ok(())
}

#[derive(Debug)]
struct Book {
    edit: doc::Edit,
    first: EntityId,
    count: usize,
}

fn prepare(paths: Vec<PathBuf>, job: &JobContext) -> Result<Book, String> {
    let (title, paths) = pages(paths)?;
    let count = paths.len();
    if count > MAX_PAGES {
        return Err(tr!("open-comic-heavy"));
    }
    // A cold launch may still be indexing local typefaces. Only
    // the worker waits, and only once for the entire book.
    let started = sue_core::clock::Instant::now();
    let mut budget = RESIDENT_LIMIT;
    let parent = Entity::empty(title, story::STORY).with_property(story::BINDING, "left");
    let story = parent.id();
    let mut first = None;
    let label = tr!("open-comic-label");
    let mut edit = doc::Edit::new(label.clone()).then(SpawnEntity::new(parent));
    for (index, (path, key)) in paths
        .iter()
        .zip(OrderKey::sequence(None, count))
        .enumerate()
    {
        if job.is_cancelled() {
            return Err(tr!("open-comic-failed"));
        }
        let bytes = read(path, FILE_LIMIT).map_err(|e| failure(path, e))?;
        budget = budget
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| tr!("open-comic-heavy"))?;
        let source = clip_io::read_for_editing(&bytes).map_err(|e| failure(path, e))?;
        reserve(&source, &mut budget)?;
        if job.is_cancelled() {
            return Err(tr!("open-comic-failed"));
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        if source
            .paths()
            .iter()
            .any(|(_, layer)| matches!(&layer.content, Some(sue_io::clip::ClipContent::Text(_))))
        {
            while !sue_wm::fonts::ready() && started.elapsed() < Duration::from_secs(4) {
                if job.is_cancelled() {
                    return Err(tr!("open-comic-failed"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
        let (page, id, _) =
            clip_io::new_picture(&source, &name, &label).map_err(|e| failure(path, e))?;
        first.get_or_insert(id);
        edit = edit
            .then(page)
            .then(Relate::new(Relation::new(story, CHILD, id).ordered(key)));
        job.set_progress((index + 1) as f32 / count as f32);
    }
    Ok(Book {
        edit,
        first: first.ok_or_else(|| tr!("open-comic-empty"))?,
        count,
    })
}

pub(super) struct Loading(JobHandle<Book>);
impl std::fmt::Debug for Loading {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Comic")
            .field("progress", &self.0.progress())
            .finish()
    }
}
impl Drop for Loading {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl SuePaint {
    pub(in crate::studio) fn start_comic(
        &mut self,
        cx: &mut AppletContext<'_>,
        paths: Vec<PathBuf>,
    ) {
        static POOL: OnceLock<JobPool> = OnceLock::new();
        let pool = POOL.get_or_init(|| JobPool::new(1));
        if pool.threads() == 0 || self.files.comic.is_some() {
            cx.fail(tr!("open-comic-failed"));
            return;
        }
        self.files.comic = Some(Loading(pool.spawn("comic", move |job| prepare(paths, job))));
    }

    pub(in crate::studio) fn comic_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        if let Some(mut loading) = self.files.comic.take() {
            let title = tr!("open-comic-label");
            let clicked = Dialog::new("open-comic", &title, theme)
                .width(390.)
                .cancel_as(tr!("open-comic-cancel"))
                .show(ctx, |ui| {
                    let percent = (loading.0.progress() * 100.).round() as usize;
                    ui.strong(tr!("open-comic-progress", percent = percent));
                    ui.label(tr!("open-comic-tip"));
                })
                .answer;
            if clicked.is_some() {
                return true;
            }
            match loading.0.try_take() {
                None => {
                    self.files.comic = Some(loading);
                    ctx.request_repaint_after(Duration::from_millis(40));
                }
                Some(Err(JobError::Failed(message))) => cx.fail(message),
                Some(Err(_)) => cx.fail(tr!("open-comic-failed")),
                Some(Ok(book)) => {
                    let opened = self.start_work(cx, |paint, cx| {
                        let opened = Self::apply(cx, book.edit);
                        if opened {
                            paint.activate(&cx.world.arena, book.first);
                        }
                        opened
                    });
                    if opened {
                        self.open_page_manager(cx);
                        if let Some(pages) = &mut self.page_view {
                            pages.docked = ctx.content_rect().width() >= 960.;
                        }
                        cx.notify(tr!("open-comic-loaded", count = book.count));
                    }
                    ctx.request_repaint();
                }
            }
            return true;
        }
        if !self.files.import_details {
            return false;
        }
        let answer = self.import_report(ctx, cx, theme);
        self.files.import_details = answer.is_none();
        if answer == Some(Answer::Alternate) {
            self.open_page_manager(cx);
        }
        true
    }

    pub(crate) fn show_import_report(&mut self) {
        let picture = self.picture();
        self.files.review.read(picture);
        self.files.import_details = true;
        self.files.issues_only = false;
    }

    fn import_report(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Option<Answer> {
        let title = tr!("open-comic-report");
        let mut dialog = Dialog::new("clip-import-report", &title, theme)
            .width(640.)
            .cancel_as(tr!("close"));
        let picture = self
            .picture()
            .and_then(|id| cx.world.arena.get_by_id(id).ok());
        if self.story_here(&cx.world.arena).is_some() {
            dialog = dialog.alternate(tr!("import-details-pages"));
        }
        let mut copied = false;
        let sheet = Sheet::new(picture, &self.files.review);
        let result = dialog
            .show(ctx, |ui| {
                let Some(sheet) = &sheet else {
                    ui.label(tr!("import-details-empty"));
                    return;
                };
                ui.strong(&sheet.heading);
                if let Some((total, intro)) = &sheet.description {
                    ui.label(total);
                    ui.weak(intro);
                }
                ui.add_space(theme.space(Space::P8));
                ui.horizontal_wrapped(|ui| {
                    if sue_wm::ui::button("copy-report", &tr!("import-details-copy"))
                        .show(ui, theme)
                        .clicked()
                    {
                        ctx.copy_text(sheet.text());
                        copied = true;
                    }
                    if sheet.can_filter()
                        && checkbox(
                            "issues",
                            &tr!("import-details-review"),
                            self.files.issues_only,
                        )
                        .show(ui, theme)
                        .clicked()
                    {
                        self.files.issues_only = !self.files.issues_only;
                    }
                });
                ui.add_space(theme.space(Space::P8));
                for note in &sheet.notes {
                    ui.separator();
                    ui.add(egui::Label::new(egui::RichText::new(&note.title).strong()).wrap());
                    ui.add(egui::Label::new(&note.detail).wrap());
                }
                for item in sheet
                    .labels
                    .iter()
                    .filter(|item| !self.files.issues_only || item.review)
                {
                    ui.separator();
                    let name = if item.name.is_empty() {
                        &item.kind
                    } else {
                        item.name
                    };
                    ui.add(egui::Label::new(egui::RichText::new(name).strong()).wrap());
                    let note = format!("{}  /  {}", item.kind, item.status);
                    if item.review {
                        ui.label(note);
                    } else {
                        ui.weak(note);
                    }
                }
            })
            .answer;
        if copied {
            cx.notify(tr!("import-details-copied"));
        }
        result
    }
}

/// A view of the active page and the relevant recent imports, created
/// only on demand. Copy uses these same rows, including extra caveats.
pub(super) struct Sheet<'a> {
    heading: String,
    description: Option<(String, String)>,
    labels: Vec<Entry<'a>>,
    notes: Vec<review::Note>,
}

impl<'a> Sheet<'a> {
    pub(super) fn new(picture: Option<&'a Entity>, recent: &review::Review) -> Option<Self> {
        let notes = recent.notes(picture);
        let Some((image, (rows, psd))) =
            picture.and_then(|image| review::rows(image).map(|rows| (image, rows)))
        else {
            return (!notes.is_empty()).then(|| Self {
                heading: tr!("import-review-heading"),
                description: None,
                labels: Vec::new(),
                notes,
            });
        };
        let labels = rows.iter().filter_map(Entry::of).collect::<Vec<_>>();
        let editable = labels.iter().filter(|line| line.text).count();
        let review = labels.iter().filter(|line| line.review).count() + notes.len();
        let heading = tr!(
            "import-details-for",
            page = image.name(),
            count = labels.len()
        );
        let total = tr!("import-details-body", count = editable, review = review);
        let intro = if psd {
            tr!("import-photoshop-intro")
        } else {
            tr!("import-details-intro")
        };
        Some(Self {
            heading,
            description: Some((total, intro)),
            labels,
            notes,
        })
    }

    pub(super) fn can_filter(&self) -> bool {
        self.labels.iter().any(|entry| entry.review)
            || (!self.notes.is_empty() && !self.labels.is_empty())
    }

    pub(super) fn text(&self) -> String {
        let mut report = format!("{}\n", self.heading);
        if let Some((total, _)) = &self.description {
            report.push_str(total);
            report.push('\n');
        }
        for note in &self.notes {
            report.push_str(&format!("{}\n{}\n", note.title, note.detail));
        }
        for entry in &self.labels {
            report.push_str(&format!(
                "{}  |  {}  |  {}\n",
                entry.name, entry.kind, entry.status
            ));
        }
        report
    }
}

struct Entry<'a> {
    name: &'a str,
    kind: String,
    status: String,
    text: bool,
    review: bool,
}

impl<'a> Entry<'a> {
    fn of(row: &'a Value) -> Option<Self> {
        let (name, kind, status, review) = review::columns(row)?;
        let text = kind == "text";
        let profile = kind == "ps-profile";
        let kind = match kind {
            "text" => tr!("import-details-text"),
            "vector" => tr!("import-details-vector"),
            "pixels" => tr!("import-details-pixels"),
            "folder" => tr!("import-details-folder"),
            "part" => tr!("import-details-part"),
            "masked" => tr!("import-photoshop-mask"),
            "raster" => tr!("import-photoshop-raster"),
            "ps-text" => tr!("psd-text"),
            "ps-shapes" => tr!("psd-shapes"),
            "ps-other" => tr!("psd-other"),
            "ps-adjustments" => tr!("psd-adjustments"),
            "ps-effects" => tr!("psd-effects"),
            "ps-objects" => tr!("psd-objects"),
            "ps-depth" => tr!("psd-depth"),
            "ps-profile" => tr!("psd-profile-ignored"),
            _ => tr!("import-details-layer"),
        };
        let status = match status {
            _ if profile => tr!("import-review-check-profile"),
            "font" => tr!("import-details-font"),
            "kept" => tr!("import-details-kept"),
            "missing" => tr!("import-details-lost"),
            "pixels" => tr!("import-details-flat"),
            "ok" if review => tr!("import-details-further"),
            "ok" => tr!("import-details-ok"),
            _ => tr!("import-details-approx"),
        };
        Some(Self {
            name,
            kind,
            status,
            text,
            review,
        })
    }
}
