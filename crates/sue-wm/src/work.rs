//! The work Sue remembers between runs, shared by every studio and tool and
//! listed on the Hub: the files and projects opened and saved lately, and
//! the work Sue kept by itself while it was not saved (autosaves).
//!
//! It lives in a folder of Sue's own. `recent.txt` lists the files, one per
//! line; `autosave/` holds each kept project as `<id>.sue` with a note
//! about it in `<id>.txt`. Both start with a format line, so a later Sue
//! reads them. A list without a folder (tests, the self-check) remembers
//! nothing on disk.
//!
//! Work kept again after a small change costs only that change: the
//! change goes as a record onto `<id>.journal` beside the whole `<id>.sue`
//! ([`sue_core::journal`], described in `docs/autosave-journal.md`), and
//! once the journal outgrows the whole file the work is written whole
//! again and the journal starts over ([`Autosave::write`]).

use std::path::{Path, PathBuf};
use sue_core::SueFile;
use sue_core::file::Chunk;
use sue_platform::time::UNIX_EPOCH;

use crate::AppletId;

mod recovery;
pub use recovery::{RecoveryPoint, RecoveryPoints};

/// The first line of `recent.txt`.
const RECENT_HEADER: &str = "# Sue recent files, format 1";
/// The first line of an autosave's note.
const NOTE_HEADER: &str = "# Sue autosave, format 1";
/// A journal is compacted once it holds more bytes than this, or than
/// the whole kept file if that is larger.
const COMPACT_BYTES: u64 = 4 << 20;
/// A journal is compacted once it holds this many records.
const COMPACT_RECORDS: usize = 256;
/// How many files the list remembers at most.
const KEEP: usize = 100;

/// The extension a kept work's note takes while it is set aside.
const ASIDE: &str = "aside";
/// The first line of `labels.txt`.
const LABELS_HEADER: &str = "# Sue labels, format 1";

/// Seconds since 1970, as the list keeps times.
#[must_use]
pub fn unix_now() -> u64 {
    sue_core::clock::system_now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// How long ago `then` was, as people say it: `just now`, `5 minutes ago`,
/// `yesterday`, or a date such as `2026-10-12` after a week.
#[must_use]
pub fn ago(then: u64, now: u64) -> String {
    let seconds = now.saturating_sub(then);
    match seconds {
        0..60 => tr!("ago-just-now"),
        60..3_600 => tr!("ago-minutes", count = seconds / 60),
        3_600..86_400 => tr!("ago-hours", count = seconds / 3_600),
        86_400..172_800 => tr!("ago-yesterday"),
        172_800..604_800 => tr!("ago-days", count = seconds / 86_400),
        _ => date_of(then),
    }
}

/// The date of `seconds` since 1970, such as `2026-10-12`.
#[must_use]
pub fn date_of(seconds: u64) -> String {
    let (year, month, day) = civil_date(seconds / 86_400);
    format!("{year}-{month:02}-{day:02}")
}

/// What the person at this Sue is called where others read it (review
/// notes, a shared folder): the name in Settings, else the name they
/// signed in to the computer with.
#[must_use]
pub fn person(rice: &sue_rice::RiceSchema) -> String {
    let set = rice.get_str("general.your_name").unwrap_or("").trim();
    if !set.is_empty() {
        // One line, and short enough for a file name.
        return set.chars().filter(|c| !c.is_control()).take(40).collect();
    }
    sue_platform::user_name().unwrap_or_else(|| tr!("person-unnamed"))
}

/// The calendar date of a day counted from 1970-01-01 (Howard Hinnant's
/// civil-from-days).
fn civil_date(days: u64) -> (i64, u32, u32) {
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// A file name as people read it: `story.sue` gives `story`.
pub(crate) fn title_of(path: &Path) -> String {
    path.file_stem().or_else(|| path.file_name()).map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// A file or project opened or saved lately.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentFile {
    /// Where it is.
    pub path: PathBuf,
    /// When it was last opened, in seconds since 1970 (0: never).
    pub opened: u64,
    /// When it was last saved (0: never).
    pub saved: u64,
    /// The studio or tool it was last worked on in, if known.
    pub page: Option<AppletId>,
}

impl RecentFile {
    /// When it was last opened or saved.
    #[must_use]
    pub fn last(&self) -> u64 {
        self.opened.max(self.saved)
    }

    /// `true` for a Sue project (`.sue`).
    #[must_use]
    pub fn is_project(&self) -> bool {
        self.path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sue"))
    }

    /// Its name without the extension, e.g. `story`.
    #[must_use]
    pub fn title(&self) -> String {
        title_of(&self.path)
    }
}

/// Work Sue kept by itself while it was not saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autosave {
    /// Its id, unique to the run that kept it.
    pub id: String,
    /// The kept project.
    pub file: PathBuf,
    /// The project file it belongs to, once saved somewhere.
    pub project: Option<PathBuf>,
    /// The disk revision last opened or successfully saved, if known.
    pub project_stamp: Option<sue_platform::fs::project::Stamp>,
    /// When it was kept, in seconds since 1970.
    pub at: u64,
    /// What it holds, as people read it, e.g. `Illustration`.
    pub name: String,
    /// The studio or tool it was worked on in.
    pub page: Option<AppletId>,
}

/// The work as an [`Autosave`]'s files last kept it, so the next keep can
/// add only what changed.
#[derive(Debug)]
pub struct Kept {
    /// The work as kept. Saving into it again is incremental.
    pub file: SueFile,
    /// The whole kept file it belongs to.
    base: PathBuf,
    /// Bytes of the whole kept file.
    base_len: u64,
    /// Bytes of the journal (0: none yet).
    journal_len: u64,
    records: usize,
}

impl Kept {
    /// The work that becomes the first kept copy: `file`, with whatever
    /// it holds (chunks this build does not know included), not yet
    /// written anywhere.
    #[must_use]
    pub fn starting_from(file: SueFile) -> Self {
        Self {
            file,
            base: PathBuf::new(),
            base_len: 0,
            journal_len: 0,
            records: 0,
        }
    }

    /// How many records the journal holds (0 after a whole write).
    #[must_use]
    pub fn records(&self) -> usize {
        self.records
    }
}

impl Autosave {
    /// The journal of changes beside the kept file.
    #[must_use]
    pub fn journal(&self) -> PathBuf {
        self.file.with_extension("journal")
    }

    /// The work as kept: the whole file, with the records of its journal
    /// that are whole (a journal cut short by a crash loses at most its
    /// last record).
    ///
    /// # Errors
    /// If the kept file cannot be read.
    pub fn load(&self) -> Result<SueFile, String> {
        let base = sue_platform::fs::read(&self.file).map_err(|error| error.to_string())?;
        let journal = sue_platform::fs::read(self.journal()).unwrap_or_default();
        sue_core::journal::replay(&base, &journal)
            .map(|replay| replay.file)
            .map_err(|error| error.to_string())
    }

    /// Keeps `next` (the work now, saved into `kept.file` or a clone of
    /// it, so its pixels went incrementally) in this autosave's files,
    /// and its note. When `kept` is what these files hold and the journal
    /// is still small, only a record of the change is appended; otherwise
    /// the work is written whole, with the picture `preview` makes as its
    /// `THMB`, and the journal starts over. Runs on any thread.
    ///
    /// # Errors
    /// If a file cannot be written. The kept files then still hold the
    /// work as last kept, or a whole older record of it; the next keep
    /// writes it whole.
    pub fn write(
        &self,
        kept: Option<Kept>,
        next: SueFile,
        preview: impl FnOnce() -> Option<Chunk>,
    ) -> std::io::Result<Kept> {
        if let Some(dir) = self.file.parent() {
            sue_platform::fs::create_dir_all(dir)?;
        }
        let journal = self.journal();
        let appended = kept
            .filter(|kept| {
                kept.base == self.file
                    && kept.base_len > 0
                    && kept.journal_len <= COMPACT_BYTES.max(kept.base_len)
                    && kept.records < COMPACT_RECORDS
                    && sue_platform::fs::exists(&self.file)
            })
            .and_then(|kept| {
                let record = sue_core::journal::record(&kept.file, &next)?;
                Some((kept, record))
            });
        let state = if let Some((kept, record)) = appended {
            if kept.journal_len == 0 {
                let base = sue_platform::fs::read(&self.file)?;
                let mut whole = sue_core::journal::header(&base);
                whole.extend_from_slice(&record);
                sue_platform::write_atomic(&journal, &whole)?;
                Kept {
                    journal_len: whole.len() as u64,
                    records: 1,
                    file: next,
                    ..kept
                }
            } else {
                sue_platform::fs::append(&journal, &record)?;
                Kept {
                    journal_len: kept.journal_len + record.len() as u64,
                    records: kept.records + 1,
                    file: next,
                    ..kept
                }
            }
        } else {
            let mut whole = next;
            match preview() {
                Some(chunk) => whole.set(chunk),
                None => {
                    whole.remove(sue_core::file::THUMBNAIL);
                }
            }
            let mut written = 0_u64;
            sue_platform::write_atomic_with(&self.file, |out| {
                let mut counting = Counting {
                    out,
                    count: &mut written,
                };
                whole.write_to(&mut counting)
            })?;
            // The old journal no longer names this file; it goes.
            match sue_platform::fs::remove_file(&journal) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
            Kept {
                file: whole,
                base: self.file.clone(),
                base_len: written,
                journal_len: 0,
                records: 0,
            }
        };
        let note = self.file.with_extension("txt");
        sue_platform::write_atomic(&note, self.note().as_bytes())?;
        Ok(state)
    }

    /// Its title: the project's file name, or what it holds.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.project {
            Some(project) => title_of(project),
            None if self.name.is_empty() => tr!("untitled"),
            None => self.name.clone(),
        }
    }

    fn note(&self) -> String {
        let mut note = format!("{NOTE_HEADER}\nat={}\n", self.at);
        if let Some(project) = &self.project {
            note.push_str(&format!("project={}\n", project.display()));
            if let Some(stamp) = self.project_stamp {
                note.push_str(&format!("project-stamp={}\n", stamp.note()));
            }
        }
        if !self.name.is_empty() {
            note.push_str(&format!("name={}\n", one_line(&self.name)));
        }
        if let Some(page) = &self.page {
            note.push_str(&format!("page={page}\n"));
        }
        note
    }

    fn parse(id: &str, file: PathBuf, note: &str) -> Option<Self> {
        let mut lines = note.lines();
        if lines.next()?.trim() != NOTE_HEADER {
            return None;
        }
        let mut autosave = Self {
            id: id.to_owned(),
            file,
            project: None,
            project_stamp: None,
            at: 0,
            name: String::new(),
            page: None,
        };
        for line in lines {
            match line.split_once('=') {
                Some(("at", value)) => autosave.at = value.trim().parse().unwrap_or(0),
                Some(("project", value)) if !value.is_empty() => {
                    autosave.project = Some(PathBuf::from(value));
                }
                Some(("project-stamp", value)) => {
                    autosave.project_stamp = sue_platform::fs::project::Stamp::from_note(value);
                }
                Some(("name", value)) => autosave.name = value.to_owned(),
                Some(("page", value)) => autosave.page = AppletId::new(value.trim()).ok(),
                _ => {}
            }
        }
        Some(autosave)
    }
}

/// A writer that counts the bytes it passes on.
struct Counting<'a> {
    out: &'a mut dyn std::io::Write,
    count: &'a mut u64,
}

impl std::io::Write for Counting<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.out.write(bytes)?;
        *self.count += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// `text` on one line.
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

/// The files and projects of late and the kept work, newest first.
#[derive(Debug, Default)]
pub struct WorkList {
    /// Where the list lives; `None` keeps it in memory only.
    dir: Option<PathBuf>,
    files: Vec<RecentFile>,
    autosaves: Vec<Autosave>,
    /// The autosave this run keeps, left out of [`Self::unsaved`].
    own: Option<String>,
    /// Kept work thrown away in this run that can still come back
    /// ([`Self::set_aside`], [`Self::restore`]).
    aside: Vec<Autosave>,
    /// Files taken off the list in this run, with where each stood, so
    /// [`Self::put_back`] can bring one back to its place.
    forgotten: Vec<(usize, RecentFile)>,
    /// How many ids this run made, so each is new.
    made: u32,
    /// The labels people sort their work into, and what wears them.
    labels: Labels,
    revision: u64,
}

/// The labels people sort their work into (Work, and any they add), the
/// files each one is on, and the files marked as favorites.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Labels {
    names: Vec<String>,
    /// A label and a file it is on.
    marks: Vec<(String, PathBuf)>,
    favorites: Vec<PathBuf>,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            names: vec![tr!("label-work")],
            marks: Vec::new(),
            favorites: Vec::new(),
        }
    }
}

impl Labels {
    /// Reads `labels.txt`: `label`, `mark` and `favorite` lines, split by
    /// tabs, each path last.
    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()?.trim() != LABELS_HEADER {
            return None;
        }
        let mut labels = Self {
            names: Vec::new(),
            marks: Vec::new(),
            favorites: Vec::new(),
        };
        for line in lines {
            let mut parts = line.splitn(3, '\t');
            match (parts.next(), parts.next(), parts.next()) {
                (Some("label"), Some(name), None) if !name.is_empty() => {
                    labels.names.push(name.to_owned());
                }
                (Some("mark"), Some(name), Some(path)) if !path.is_empty() => {
                    labels.marks.push((name.to_owned(), PathBuf::from(path)));
                }
                (Some("favorite"), Some(path), None) if !path.is_empty() => {
                    labels.favorites.push(PathBuf::from(path));
                }
                _ => {}
            }
        }
        Some(labels)
    }

    fn text(&self) -> String {
        let mut text = format!("{LABELS_HEADER}\n");
        for name in &self.names {
            text.push_str(&format!("label\t{name}\n"));
        }
        for (name, path) in &self.marks {
            text.push_str(&format!("mark\t{name}\t{}\n", path.display()));
        }
        for path in &self.favorites {
            text.push_str(&format!("favorite\t{}\n", path.display()));
        }
        text
    }
}

/// A label's name as kept: one line, no tabs, trimmed.
fn label_name(name: &str) -> String {
    one_line(name).replace('\t', " ").trim().to_owned()
}

/// A change to the labels of the work Sue remembers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelEdit {
    /// Adds a label.
    Add(String),
    /// Renames a label, keeping what it is on.
    Rename {
        /// Its name now.
        from: String,
        /// Its new name.
        to: String,
    },
    /// Removes a label from the list and from every file.
    Remove(String),
    /// Puts a label on a file (`on`) or takes it off.
    Mark {
        /// The file.
        path: PathBuf,
        /// The label.
        label: String,
        /// On or off.
        on: bool,
    },
    /// Set the labels on one file together, including any new names.
    ForFile {
        /// The project whose catalog entry is being organized.
        path: PathBuf,
        /// The complete set to show.
        names: Vec<String>,
    },
    /// Marks a file as a favorite (`on`) or not.
    Favorite {
        /// The file.
        path: PathBuf,
        /// On or off.
        on: bool,
    },
}

impl WorkList {
    /// The list kept in `dir`, read from it.
    #[must_use]
    pub fn open(dir: PathBuf) -> Self {
        let mut list = Self {
            dir: Some(dir),
            ..Self::default()
        };
        list.read();
        list
    }

    /// The folder the list lives in, if any.
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Goes up on every change, so a menu built from the list knows when to
    /// build itself again.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn recent_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("recent.txt"))
    }

    fn labels_path(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("labels.txt"))
    }

    fn read_labels(&mut self) {
        if let Some(labels) = self
            .labels_path()
            .and_then(|path| sue_platform::fs::read_to_string(path).ok())
            .and_then(|text| Labels::parse(&text))
        {
            self.labels = labels;
        }
    }

    fn write_labels(&self) -> std::io::Result<()> {
        let Some(path) = self.labels_path() else {
            return Ok(());
        };
        if let Some(dir) = path.parent() {
            sue_platform::fs::create_dir_all(dir)?;
        }
        sue_platform::write_atomic(&path, self.labels.text().as_bytes())
    }

    /// The labels people sort their work into, in their order.
    #[must_use]
    pub fn labels(&self) -> &[String] {
        &self.labels.names
    }

    /// `true` when `label` is on `path`.
    #[must_use]
    pub fn has_label(&self, path: &Path, label: &str) -> bool {
        self.labels
            .marks
            .iter()
            .any(|(name, marked)| name == label && marked == path)
    }

    /// `true` when `path` is a favorite.
    #[must_use]
    pub fn is_favorite(&self, path: &Path) -> bool {
        self.labels.favorites.iter().any(|marked| marked == path)
    }

    /// A favorite may still be in the library after the recent list rolls over.
    pub(crate) fn favorite_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.labels.favorites.iter()
    }

    /// Names on this project, in assignment order.
    pub(crate) fn labels_for<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a str> {
        self.labels
            .marks
            .iter()
            .filter_map(move |(label, marked)| (marked == path).then_some(label.as_str()))
    }

    /// Changes the labels and writes them.
    ///
    /// # Errors
    /// If the labels cannot be written; the change still holds for this
    /// run.
    pub fn edit_labels(&mut self, edit: &LabelEdit) -> std::io::Result<()> {
        let labels = &mut self.labels;
        match edit {
            LabelEdit::Add(name) => {
                let name = label_name(name);
                if name.is_empty() || labels.names.contains(&name) {
                    return Ok(());
                }
                labels.names.push(name);
            }
            LabelEdit::Rename { from, to } => {
                let to = label_name(to);
                if to.is_empty() || labels.names.contains(&to) {
                    return Ok(());
                }
                for name in labels
                    .names
                    .iter_mut()
                    .chain(labels.marks.iter_mut().map(|(name, _)| name))
                {
                    if name == from {
                        name.clone_from(&to);
                    }
                }
            }
            LabelEdit::Remove(name) => {
                labels.names.retain(|known| known != name);
                labels.marks.retain(|(known, _)| known != name);
            }
            LabelEdit::Mark { path, label, on } => {
                labels
                    .marks
                    .retain(|(name, marked)| !(name == label && marked == path));
                if *on && labels.names.contains(label) {
                    labels.marks.push((label.clone(), path.clone()));
                }
            }
            LabelEdit::ForFile { path, names } => {
                let mut seen = std::collections::HashSet::new();
                labels.marks.retain(|(_, marked)| marked != path);
                for name in names {
                    let name = label_name(name);
                    if !name.is_empty() && seen.insert(name.clone()) {
                        if !labels.names.contains(&name) {
                            labels.names.push(name.clone());
                        }
                        labels.marks.push((name, path.clone()));
                    }
                }
            }
            LabelEdit::Favorite { path, on } => {
                labels.favorites.retain(|marked| marked != path);
                if *on {
                    labels.favorites.push(path.clone());
                }
            }
        }
        self.revision += 1;
        self.write_labels()
    }

    fn autosave_dir(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|dir| dir.join("autosave"))
    }

    fn read(&mut self) {
        self.purge_aside();
        self.files = self
            .recent_path()
            .and_then(|path| sue_platform::fs::read_to_string(path).ok())
            .map(|text| parse_recent(&text))
            .unwrap_or_default();
        self.read_autosaves();
        self.read_labels();
        self.revision += 1;
    }

    fn read_autosaves(&mut self) {
        let mut autosaves = Vec::new();
        if let Some(entries) = self
            .autosave_dir()
            .and_then(|dir| sue_platform::list_dir(&dir, true).ok())
        {
            for entry in entries {
                let note = entry.path;
                if note.extension().and_then(|ext| ext.to_str()) != Some("txt") {
                    continue;
                }
                let Some(id) = note.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                let file = note.with_extension("sue");
                if !sue_platform::fs::is_file(&file) {
                    continue;
                }
                if let Some(autosave) = sue_platform::fs::read_to_string(&note)
                    .ok()
                    .and_then(|text| Autosave::parse(id, file, &text))
                {
                    autosaves.push(autosave);
                }
            }
        }
        autosaves.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        self.autosaves = autosaves;
    }

    /// Reads the list again (another run may have changed it) and lets go
    /// of kept work its project file has since caught up with. Files that
    /// are gone stay on the list: Sue START shows them greyed until they
    /// are removed ([`Self::forget`]).
    pub fn refresh(&mut self) {
        if self.dir.is_some() {
            self.files = self
                .recent_path()
                .and_then(|path| sue_platform::fs::read_to_string(path).ok())
                .map(|text| parse_recent(&text))
                .unwrap_or_default();
            self.read_autosaves();
            self.read_labels();
        }
        let stale: Vec<String> = self
            .autosaves
            .iter()
            .filter(|autosave| Some(&autosave.id) != self.own.as_ref())
            .filter(|autosave| {
                autosave
                    .project
                    .as_ref()
                    // A cached provider document may have been refreshed
                    // from elsewhere. Only a confirmed save releases it.
                    .filter(|project| !sue_platform::fs::provider_project(project))
                    // In a shared folder it may be somebody else who saved.
                    .filter(|project| crate::shared::SharedFolder::of(project).is_none())
                    .and_then(|project| sue_platform::fs::metadata(project).ok())
                    .and_then(|metadata| metadata.modified())
                    .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
                    .is_some_and(|modified| modified.as_secs() > autosave.at)
            })
            .map(|autosave| autosave.id.clone())
            .collect();
        for id in stale {
            let _ = self.discard(&id);
        }
        self.revision += 1;
    }

    /// Puts `path` first: opened (or `saved`) at `now`, in `page`.
    ///
    /// # Errors
    /// If the list cannot be written; it is still remembered for this run.
    pub fn remember(
        &mut self,
        path: &Path,
        saved: bool,
        page: Option<AppletId>,
        now: u64,
    ) -> std::io::Result<()> {
        let text = path.to_string_lossy();
        if text.is_empty() || text.contains(['\n', '\r']) {
            return Ok(());
        }
        let mut file = match self.files.iter().position(|file| file.path == path) {
            Some(index) => self.files.remove(index),
            None => RecentFile {
                path: path.to_path_buf(),
                opened: 0,
                saved: 0,
                page: None,
            },
        };
        if saved {
            file.saved = now;
        } else {
            file.opened = now;
        }
        if page.is_some() {
            file.page = page;
        }
        self.files.insert(0, file);
        self.files.truncate(KEEP);
        self.revision += 1;
        self.write_recent()
    }

    /// Forgets `path`.
    ///
    /// # Errors
    /// If the list cannot be written.
    pub fn forget(&mut self, path: &Path) -> std::io::Result<()> {
        let Some(index) = self.files.iter().position(|file| file.path == path) else {
            return Ok(());
        };
        let file = self.files.remove(index);
        self.forgotten.retain(|(_, kept)| kept.path != path);
        self.forgotten.push((index, file));
        self.revision += 1;
        self.write_recent()
    }

    /// Brings `path` back to the place it had before [`Self::forget`]
    /// took it off in this run, with its times and page. Returns `false`
    /// when there is nothing to bring back, or it is on the list again.
    ///
    /// # Errors
    /// If the list cannot be written.
    pub fn put_back(&mut self, path: &Path) -> std::io::Result<bool> {
        let Some(at) = self
            .forgotten
            .iter()
            .position(|(_, file)| file.path == path)
        else {
            return Ok(false);
        };
        let (index, file) = self.forgotten.remove(at);
        if self.files.iter().any(|file| file.path == path) {
            return Ok(false);
        }
        self.files.insert(index.min(self.files.len()), file);
        self.revision += 1;
        self.write_recent()?;
        Ok(true)
    }

    fn write_recent(&self) -> std::io::Result<()> {
        let Some(path) = self.recent_path() else {
            return Ok(());
        };
        let mut text = format!("{RECENT_HEADER}\n");
        for file in &self.files {
            let page = file.page.as_ref().map_or("", AppletId::as_str);
            text.push_str(&format!(
                "{}\t{}\t{page}\t{}\n",
                file.opened,
                file.saved,
                file.path.display()
            ));
        }
        if let Some(dir) = path.parent() {
            sue_platform::fs::create_dir_all(dir)?;
        }
        sue_platform::write_atomic(&path, text.as_bytes())
    }

    /// The files and projects of late, newest first.
    pub fn recent(&self) -> impl Iterator<Item = &RecentFile> {
        self.files.iter()
    }

    /// The Sue projects the list knows, by name.
    #[must_use]
    pub fn projects(&self) -> Vec<&RecentFile> {
        let mut projects: Vec<&RecentFile> =
            self.files.iter().filter(|file| file.is_project()).collect();
        projects.sort_by_cached_key(|file| (file.title().to_lowercase(), file.path.clone()));
        projects
    }

    /// The work other runs kept and nobody saved, newest first.
    pub fn unsaved(&self) -> impl Iterator<Item = &Autosave> {
        self.autosaves
            .iter()
            .filter(|autosave| Some(&autosave.id) != self.own.as_ref())
    }

    /// The kept work with `id`.
    #[must_use]
    pub fn autosave(&self, id: &str) -> Option<&Autosave> {
        self.autosaves.iter().find(|autosave| autosave.id == id)
    }

    /// The id this run keeps its work under, made on first use.
    pub fn own_id(&mut self, now: u64) -> String {
        if let Some(id) = &self.own {
            return id.clone();
        }
        self.made += 1;
        let id = format!("{now}-{}-{}", sue_platform::process_id(), self.made);
        self.own = Some(id.clone());
        id
    }

    /// Keeps whatever comes next apart from the work kept so far, which
    /// stays for the Hub to offer (another project replaced it).
    pub fn start_over(&mut self) {
        self.own = None;
        self.revision += 1;
    }

    /// This run keeps its work under `id` from now on (it took over that
    /// kept work).
    pub fn adopt(&mut self, id: &str) {
        self.own = Some(id.to_owned());
        self.revision += 1;
    }

    /// Keeps `bytes` (a `.sue` project) as this run's work, with what it
    /// holds; `project` is the file it belongs to, if saved somewhere.
    ///
    /// # Errors
    /// If the files cannot be written.
    pub fn keep(
        &mut self,
        bytes: &[u8],
        project: Option<&Path>,
        name: &str,
        page: Option<AppletId>,
        now: u64,
    ) -> std::io::Result<()> {
        let Some(slot) = self.next_keep(project, name, page, now) else {
            return Ok(());
        };
        if let Some(folder) = slot.file.parent() {
            sue_platform::fs::create_dir_all(folder)?;
        }
        sue_platform::write_atomic(&slot.file, bytes)?;
        // Any journal left there describes older bytes; none at all is fine.
        if let Err(error) = sue_platform::fs::remove_file(slot.journal())
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let note_file = slot.file.with_extension("txt");
        sue_platform::write_atomic(&note_file, slot.note().as_bytes())?;
        self.kept(slot);
        Ok(())
    }

    /// The autosave this run's work is kept as next: its id, files and
    /// note, with nothing written yet ([`Autosave::write`] writes it, on
    /// any thread, and [`Self::kept`] lists it). `None` for a list without
    /// a folder.
    pub fn next_keep(
        &mut self,
        project: Option<&Path>,
        name: &str,
        page: Option<AppletId>,
        now: u64,
    ) -> Option<Autosave> {
        let id = self.own_id(now);
        let dir = self.autosave_dir()?;
        Some(Autosave {
            file: dir.join(format!("{id}.sue")),
            id,
            project: project.map(Path::to_path_buf),
            project_stamp: None,
            at: now,
            name: name.to_owned(),
            page,
        })
    }

    /// Lists `autosave`, just written, as this run's kept work.
    pub fn kept(&mut self, autosave: Autosave) {
        self.autosaves.retain(|kept| kept.id != autosave.id);
        self.autosaves.insert(0, autosave);
        self.revision += 1;
    }

    /// Lets go of this run's kept work (it was saved, or there is none).
    ///
    /// # Errors
    /// If the files cannot be removed.
    pub fn release(&mut self) -> std::io::Result<()> {
        match self.own.clone() {
            Some(id) => self.discard(&id),
            None => Ok(()),
        }
    }

    /// Throws away the kept work with `id` so that it can still come back
    /// in this run: it leaves the list at once and its note is renamed
    /// (`.aside`), so no run lists it; [`Self::restore`] brings it back,
    /// and the next start of Sue deletes its files. Returns what was set
    /// aside, `None` when there is no such work.
    ///
    /// # Errors
    /// If its note cannot be renamed; the work then stays on the list.
    pub fn set_aside(&mut self, id: &str) -> std::io::Result<Option<Autosave>> {
        let Some(index) = self.autosaves.iter().position(|kept| kept.id == id) else {
            return Ok(None);
        };
        let note = self.autosaves[index].file.with_extension("txt");
        sue_platform::fs::rename(&note, note.with_extension(ASIDE))?;
        let autosave = self.autosaves.remove(index);
        self.aside.retain(|kept| kept.id != id);
        self.aside.push(autosave.clone());
        self.revision += 1;
        Ok(Some(autosave))
    }

    /// Brings back the kept work with `id` that [`Self::set_aside`] threw
    /// away. Returns `false` when there is none to bring back (another
    /// start of Sue deleted it meanwhile).
    ///
    /// # Errors
    /// If its note cannot be renamed back.
    pub fn restore(&mut self, id: &str) -> std::io::Result<bool> {
        let Some(index) = self.aside.iter().position(|kept| kept.id == id) else {
            return Ok(false);
        };
        let note = self.aside[index].file.with_extension("txt");
        match sue_platform::fs::rename(note.with_extension(ASIDE), &note) {
            Ok(()) if sue_platform::fs::is_file(&self.aside[index].file) => {}
            Ok(()) => {
                let _ = sue_platform::fs::remove_file(&note);
                self.aside.remove(index);
                return Ok(false);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.aside.remove(index);
                return Ok(false);
            }
            Err(error) => return Err(error),
        }
        let autosave = self.aside.remove(index);
        self.autosaves.push(autosave);
        self.autosaves
            .sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        self.revision += 1;
        Ok(true)
    }

    /// Deletes the files of kept work an earlier run set aside.
    fn purge_aside(&mut self) {
        let Some(entries) = self
            .autosave_dir()
            .and_then(|dir| sue_platform::list_dir(&dir, true).ok())
        else {
            return;
        };
        for entry in entries {
            let note = entry.path;
            if note.extension().and_then(|ext| ext.to_str()) != Some(ASIDE) {
                continue;
            }
            for file in [
                note.with_extension("sue"),
                note.with_extension("journal"),
                note.clone(),
            ] {
                let _ = sue_platform::fs::remove_file(&file);
            }
        }
    }

    /// Throws away the kept work with `id`.
    ///
    /// # Errors
    /// If its files cannot be removed.
    pub fn discard(&mut self, id: &str) -> std::io::Result<()> {
        let Some(index) = self.autosaves.iter().position(|kept| kept.id == id) else {
            return Ok(());
        };
        let autosave = self.autosaves.remove(index);
        self.revision += 1;
        for file in [
            autosave.file.clone(),
            autosave.journal(),
            autosave.file.with_extension("txt"),
        ] {
            match sue_platform::fs::remove_file(&file) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

/// Reads `recent.txt`: `opened`, `saved`, the page and the path, split by
/// tabs (the path last, so it may hold anything but a line break).
fn parse_recent(text: &str) -> Vec<RecentFile> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some(RECENT_HEADER) {
        return Vec::new();
    }
    lines
        .filter_map(|line| {
            let mut parts = line.splitn(4, '\t');
            let opened = parts.next()?.parse().ok()?;
            let saved = parts.next()?.parse().ok()?;
            let page = parts.next()?;
            let path = parts.next().filter(|path| !path.is_empty())?;
            Some(RecentFile {
                path: PathBuf::from(path),
                opened,
                saved,
                page: AppletId::new(page).ok(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let unique = sue_core::clock::system_now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "sue-work-{tag}-{}-{unique}",
            sue_platform::process_id()
        ));
        sue_platform::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn recovery_points_rotate_per_project_and_reopen_without_the_original() {
        let root = temp("recovery-points-rotation");
        let store = WorkList::open(root.clone()).recovery_points().unwrap();
        let mut file = SueFile::new();
        file.set_arena(&sue_core::Arena::default());
        let first = sue_core::EntityId::new();
        let second = sue_core::EntityId::new();
        let other = store
            .create("Other", None, (second, "Untitled"), &file)
            .unwrap();
        let path = root.join("a").join("scene.sue");
        let sibling = root.join("b").join("scene.sue");
        let saved = store
            .create("Sibling", Some(&sibling), (first, ""), &file)
            .unwrap();
        for project in [None, Some(path.as_path())] {
            for index in 0..RecoveryPoints::KEEP + 2 {
                let point = store
                    .create(
                        &format!("Pass {index}"),
                        project,
                        (first, "Untitled"),
                        &file,
                    )
                    .unwrap();
                store.rotate(&point).unwrap();
            }
        }
        let reopened = WorkList::open(root.clone()).recovery_points().unwrap();
        let (points, broken) = reopened.list().unwrap();
        assert_eq!(broken, 0);
        assert_eq!(points.len(), RecoveryPoints::KEEP * 2 + 2);
        assert!(points.contains(&other));
        assert!(points.contains(&saved));
        assert!(
            points
                .iter()
                .all(|p| !matches!(p.name(), "Pass 0" | "Pass 1"))
        );
        let recovered = root.join("copy.sue");
        reopened.copy_to(other.id, &recovered).unwrap();
        assert_eq!(sue_platform::fs::read(&recovered).unwrap(), file.to_bytes());
        assert!(!path.exists() && !sibling.exists());
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn recovery_points_skip_cut_or_foreign_notes_and_refuse_corrupt_documents() {
        use sue_platform::fs;
        let root = temp("recovery-points-damage");
        let store = WorkList::open(root.clone()).recovery_points().unwrap();
        let mut file = SueFile::new();
        file.set_arena(&sue_core::Arena::default());
        let anchor = (sue_core::EntityId::new(), "Study");
        for name in [" ", "bad\nlabel", &"界".repeat(101)] {
            assert!(store.create(name, None, anchor, &file).is_err());
        }
        let good = store
            .create("  First / 第二  ", None, anchor, &file)
            .unwrap();
        assert_eq!(good.name(), "First / 第二");
        let dir = root.join("points");
        let path = |id| dir.join(format!("{id}.suepoint"));
        let point_file = path(good.id);
        let mut bytes = fs::read(&point_file).unwrap();
        let forged = path(sue_core::EntityId::new());
        fs::write(&forged, &bytes).unwrap();
        let foreign = dir.join("family.sue");
        fs::write(&foreign, b"family project").unwrap();
        let cut = path(sue_core::EntityId::new());
        fs::write(&cut, &bytes[..bytes.len() - 5]).unwrap();
        let (list, broken) = store.list().unwrap();
        assert_eq!(list.as_slice(), std::slice::from_ref(&good));
        assert_eq!(broken, 2);
        assert!(store.copy_to(good.id, &foreign).is_err());
        assert_eq!(fs::read(&foreign).unwrap(), b"family project");
        // The note still reads, but a project chunk no longer checks out.
        let n = file.to_bytes().len();
        bytes[n - 21] ^= 1;
        fs::write(&point_file, &bytes).unwrap();
        let destination = root.join("unsafe.sue");
        assert!(store.copy_to(good.id, &destination).is_err());
        assert!(!destination.exists());
        // A torn note cannot become visible or be used to authorize pruning.
        bytes[n] ^= 1;
        fs::write(&point_file, &bytes).unwrap();
        assert_eq!(store.list().unwrap(), (Vec::new(), 3));
        assert!(store.rotate(&good).is_err());
        for index in 0..=RecoveryPoints::KEEP {
            let new = store
                .create(&index.to_string(), None, anchor, &file)
                .unwrap();
            store.rotate(&new).unwrap();
        }
        assert_eq!(fs::read(&point_file).unwrap(), bytes);
        assert!(forged.exists() && cut.exists());
        assert_eq!(fs::read(&foreign).unwrap(), b"family project");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn files_come_back_newest_first_and_survive_a_restart() {
        let root = temp("recent");
        let picture = root.join("cat.png");
        let story = root.join("story.sue");
        let album = root.join("Album.sue");
        for file in [&picture, &story, &album] {
            sue_platform::fs::write(file, b"x").unwrap();
        }
        let paint = AppletId::new("sue-paint").unwrap();
        let mut list = WorkList::open(root.join("work"));
        list.remember(&story, true, None, 100).unwrap();
        list.remember(&picture, false, Some(paint.clone()), 200)
            .unwrap();
        list.remember(&album, false, None, 300).unwrap();
        // Opened again later, a file moves back to the top and keeps when it
        // was saved.
        list.remember(&story, false, None, 400).unwrap();
        let order: Vec<&Path> = list.recent().map(|file| file.path.as_path()).collect();
        assert_eq!(order, [story.as_path(), album.as_path(), picture.as_path()]);
        assert_eq!(list.recent().next().unwrap().saved, 100);
        assert_eq!(list.recent().next().unwrap().last(), 400);

        // Read again, the same list; the projects come by name.
        let mut again = WorkList::open(root.join("work"));
        assert_eq!(
            again.recent().cloned().collect::<Vec<_>>(),
            list.recent().cloned().collect::<Vec<_>>()
        );
        assert_eq!(again.recent().nth(2).unwrap().page, Some(paint));
        let projects: Vec<String> = again.projects().iter().map(|file| file.title()).collect();
        assert_eq!(projects, ["Album", "story"]);

        // A file that is gone stays on the list (Sue START greys it);
        // one asked for is forgotten.
        sue_platform::fs::remove_file(&album).unwrap();
        again.refresh();
        assert_eq!(again.recent().count(), 3);
        again.forget(&album).unwrap();
        again.forget(&picture).unwrap();
        assert_eq!(WorkList::open(root.join("work")).recent().count(), 1);
        // Put back, a file stands where it stood, with its times and page;
        // once only.
        assert!(again.put_back(&picture).unwrap());
        assert!(!again.put_back(&picture).unwrap());
        let read = WorkList::open(root.join("work"));
        let back: Vec<&RecentFile> = read.recent().collect();
        assert_eq!(back.len(), 2);
        assert_eq!(back[1].path, picture);
        assert_eq!(back[1].page, Some(AppletId::new("sue-paint").unwrap()));
        assert_eq!(back[1].last(), 200);
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn kept_work_shows_in_other_runs_until_saved_or_discarded() {
        let root = temp("autosave");
        let project = root.join("story.sue");
        let writer = AppletId::new("sue-writer").unwrap();
        let mut first = WorkList::open(root.join("work"));
        first
            .keep(b"one", None, "Novel", Some(writer.clone()), 1_000)
            .unwrap();
        assert_eq!(
            first.unsaved().count(),
            0,
            "a run's own work is not shown to it"
        );
        let own = first.own_id(0);

        // The next run sees it, with what it holds.
        let mut second = WorkList::open(root.join("work"));
        let kept = second.unsaved().next().cloned().unwrap();
        assert_eq!(kept.id, own);
        assert_eq!(kept.title(), "Novel");
        assert_eq!(kept.page, Some(writer));
        assert_eq!(sue_platform::fs::read(&kept.file).unwrap(), b"one");

        // Kept again after it was saved as a project, it says which.
        first
            .keep(b"two", Some(&project), "Novel", None, 2_000)
            .unwrap();
        second.refresh();
        let kept = second.unsaved().next().cloned().unwrap();
        assert_eq!(kept.title(), "story");
        assert_eq!(kept.project.as_deref(), Some(project.as_path()));

        // A run that takes it over keeps it as its own.
        second.adopt(&kept.id);
        assert_eq!(second.unsaved().count(), 0);
        // Discarded, it is gone for everyone.
        second.discard(&kept.id).unwrap();
        assert!(!kept.file.exists());
        assert_eq!(WorkList::open(root.join("work")).unsaved().count(), 0);

        // Kept work its project file caught up with is let go.
        let mut third = WorkList::open(root.join("work"));
        third.keep(b"three", Some(&project), "", None, 10).unwrap();
        sue_platform::fs::write(&project, b"saved later").unwrap();
        let mut fourth = WorkList::open(root.join("work"));
        assert_eq!(fourth.unsaved().count(), 1);
        fourth.refresh();
        assert_eq!(fourth.unsaved().count(), 0);
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn kept_work_set_aside_comes_back_until_sue_starts_again() {
        let root = temp("aside");
        let mut first = WorkList::open(root.join("work"));
        first.keep(b"one", None, "Comic", None, 1_000).unwrap();
        let mut second = WorkList::open(root.join("work"));
        let kept = second.unsaved().next().cloned().unwrap();

        // Set aside, it leaves every list at once; its files stay.
        let aside = second.set_aside(&kept.id).unwrap().unwrap();
        assert_eq!(aside, kept);
        assert_eq!(second.unsaved().count(), 0);
        second.refresh();
        assert_eq!(second.unsaved().count(), 0, "refreshing keeps it aside");
        assert!(kept.file.exists());
        // Undone, it is back where it was.
        assert!(second.restore(&kept.id).unwrap());
        assert_eq!(second.unsaved().next(), Some(&kept));
        assert!(!second.restore(&kept.id).unwrap(), "nothing left aside");

        // Set aside again, the next start of Sue deletes its files.
        second.set_aside(&kept.id).unwrap();
        assert_eq!(WorkList::open(root.join("work")).unsaved().count(), 0);
        assert!(!kept.file.exists());
        assert!(!second.restore(&kept.id).unwrap(), "its files are gone");
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_list_without_a_folder_writes_nothing() {
        let mut list = WorkList::default();
        list.remember(Path::new("/nowhere/a.sue"), true, None, 5)
            .unwrap();
        list.keep(b"x", None, "", None, 5).unwrap();
        assert_eq!(list.recent().count(), 1);
        assert_eq!(list.unsaved().count(), 0);
        assert!(list.dir().is_none());
    }

    #[test]
    fn times_read_as_people_say_them() {
        let now = 1_761_696_000; // 2025-10-29
        assert_eq!(ago(now - 5, now), "just now");
        assert_eq!(ago(now - 60, now), "a minute ago");
        assert_eq!(ago(now - 600, now), "10 minutes ago");
        assert_eq!(ago(now - 7_200, now), "2 hours ago");
        assert_eq!(ago(now - 90_000, now), "yesterday");
        assert_eq!(ago(now - 3 * 86_400, now), "3 days ago");
        assert_eq!(ago(now - 30 * 86_400, now), "2025-09-29");
        assert_eq!(civil_date(0), (1970, 1, 1));
        assert_eq!(civil_date(19_782), (2024, 2, 29));
    }

    #[test]
    fn labels_sort_work_and_survive_a_restart() {
        let root = temp("labels");
        let picture = root.join("cat.png");
        let mut list = WorkList::open(root.join("work"));
        // A first run has Work.
        assert_eq!(list.labels().len(), 1);
        let work = list.labels()[0].clone();
        list.edit_labels(&LabelEdit::Add("Comics	".to_owned()))
            .unwrap();
        list.edit_labels(&LabelEdit::Add("Comics".to_owned()))
            .unwrap();
        assert_eq!(list.labels(), [work.clone(), "Comics".to_owned()]);
        for label in [&work, "Comics", "Nowhere"] {
            list.edit_labels(&LabelEdit::Mark {
                path: picture.clone(),
                label: label.to_owned(),
                on: true,
            })
            .unwrap();
        }
        list.edit_labels(&LabelEdit::Favorite {
            path: picture.clone(),
            on: true,
        })
        .unwrap();
        // A label that is not in the list is not put on anything.
        assert!(!list.has_label(&picture, "Nowhere"));
        list.edit_labels(&LabelEdit::Rename {
            from: "Comics".to_owned(),
            to: "Manga".to_owned(),
        })
        .unwrap();
        let again = WorkList::open(root.join("work"));
        assert_eq!(again.labels(), [work.clone(), "Manga".to_owned()]);
        assert!(again.has_label(&picture, "Manga") && again.has_label(&picture, &work));
        assert!(again.is_favorite(&picture));
        // Removing a label takes it off every file.
        list.edit_labels(&LabelEdit::Remove(work.clone())).unwrap();
        list.edit_labels(&LabelEdit::Favorite {
            path: picture.clone(),
            on: false,
        })
        .unwrap();
        let again = WorkList::open(root.join("work"));
        assert_eq!(again.labels(), ["Manga".to_owned()]);
        assert!(!again.has_label(&picture, &work) && !again.is_favorite(&picture));
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    /// An arena of one 16 by 16 layer whose first pixel is `shade`.
    fn work_of(shade: u8) -> sue_core::Arena {
        let mut pixels = vec![9_u8; 16 * 16 * 4];
        pixels[0] = shade;
        let raster =
            sue_core::RasterTile2D::from_bytes(16, 16, sue_core::PixelFormat::Rgba8, pixels)
                .unwrap();
        let mut arena = sue_core::Arena::new();
        arena.spawn("Layer", raster);
        arena
    }

    /// The first pixel of the kept work.
    fn shade_of(file: &SueFile) -> u8 {
        let arena = file.arena(&sue_core::ComponentRegistry::new()).unwrap();
        let (_, entity) = arena.iter().next().unwrap();
        entity
            .component(sue_core::ComponentKind::RasterTile2D)
            .and_then(sue_core::ComponentData::as_raster)
            .and_then(sue_core::RasterTile2D::bytes)
            .unwrap()[0]
    }

    #[test]
    fn kept_work_grows_a_journal_survives_a_cut_and_is_compacted() {
        let root = temp("journal");
        let mut list = WorkList::open(root.join("work"));
        let autosave = list.next_keep(None, "Picture", None, 1_000).unwrap();
        let keep = |kept: Option<Kept>, shade: u8| {
            let mut next = kept
                .as_ref()
                .map_or_else(SueFile::new, |kept| kept.file.clone());
            next.set_arena(&work_of(shade));
            autosave
                .write(kept, next, || {
                    Some(Chunk {
                        tag: sue_core::file::THUMBNAIL,
                        version: 1,
                        payload: vec![shade],
                    })
                })
                .unwrap()
        };
        // The first keep is whole, with its preview; no journal yet.
        let kept = keep(Some(Kept::starting_from(SueFile::new())), 1);
        list.kept(autosave.clone());
        assert!(!autosave.journal().exists());
        assert_eq!(kept.records(), 0);
        let whole = sue_platform::fs::read(&autosave.file).unwrap();
        assert_eq!(shade_of(&autosave.load().unwrap()), 1);
        // The next ones go onto the journal; the whole file stays.
        let kept = keep(Some(kept), 2);
        let kept = keep(Some(kept), 3);
        assert_eq!(kept.records(), 2);
        assert_eq!(sue_platform::fs::read(&autosave.file).unwrap(), whole);
        let loaded = autosave.load().unwrap();
        assert_eq!(shade_of(&loaded), 3);
        assert_eq!(
            loaded.chunk(sue_core::file::THUMBNAIL).unwrap().payload,
            [1],
            "the preview of the whole file stands"
        );
        // A crash in the middle of the last record: the one before stands.
        let journal = sue_platform::fs::read(autosave.journal()).unwrap();
        sue_platform::fs::write(autosave.journal(), &journal[..journal.len() - 3]).unwrap();
        assert_eq!(shade_of(&autosave.load().unwrap()), 2);
        // Another run lists it with its journal, and drops both with it.
        let other = WorkList::open(root.join("work"));
        assert_eq!(other.unsaved().count(), 1);
        // Without the kept state (a failed write), the next keep is whole.
        let kept = keep(None, 4);
        assert!(!autosave.journal().exists());
        assert_eq!(shade_of(&autosave.load().unwrap()), 4);
        // Records pile up to the limit, then the work is written whole.
        let mut kept = keep(Some(kept), 5);
        for shade in 6..(6 + COMPACT_RECORDS as u8) {
            kept = keep(Some(kept), shade);
        }
        assert!(kept.records() < 5, "compacted ({} records)", kept.records());
        assert_eq!(
            shade_of(&autosave.load().unwrap()),
            5 + COMPACT_RECORDS as u8
        );
        list.discard(&autosave.id).unwrap();
        assert!(!autosave.file.exists() && !autosave.journal().exists());
        let _ = sue_platform::fs::remove_dir_all(&root);
    }
}
