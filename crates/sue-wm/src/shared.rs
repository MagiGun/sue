//! A folder several people work in: a network drive, or one that a
//! service such as Dropbox or Syncthing keeps the same on every computer.
//! Each page is an ordinary project file in it. What Sue needs besides
//! lies in [`HOME`] inside it:
//!
//! - `versions/` holds every save whole, under a name nobody else uses,
//!   so nothing two computers write there can replace each other;
//! - `open/` says who has which page open ([`claims`]).
//!
//! A cloud folder has no locks and no order: files arrive late, half, or
//! not at all, and of two saves of one page the last one to arrive simply
//! replaces the other. So a save never trusts the page's file alone. It
//! puts its whole self into `versions/` first and only then takes the
//! page's place, if that still holds what the save was made from. When it
//! does not, the save becomes a file of its own beside it, with the
//! person's name.
//!
//! What a cloud folder did to a page afterwards is seen by comparing it
//! with its versions ([`SharedFolder::look`]), and put right after a while
//! ([`SharedFolder::mend`]): a version that was made beside the page gets
//! a file of its own too, and a page thrown back to an older version gets
//! its newest one again. Which version is made from which is written in
//! the versions ([`History`]); no clock is asked.

mod claims;
mod history;
mod round;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use sue_core::file::META;
use sue_core::{SueFile, Value};
use sue_platform::fs::project::{self, Destination, Stamp};
use sue_platform::fs::{self, DirEntryInfo};

pub use claims::{BEAT, Claim, ClaimSeen, GONE, Presence};
pub use history::{History, Saved, Session, Version};
pub use round::{PageSeen, Pages, Round, Watch};

/// The folder in a shared folder that makes it one.
pub const HOME: &str = ".sue-shared";

const VERSIONS: &str = "versions";
const OPEN: &str = "open";

/// How many of the newest earlier versions of a page stay.
const NEWEST: usize = 4;
/// Of how many days before those the last version stays.
const DAYS: usize = 7;
/// How old the file of a page nobody has open gets.
const FORGET_CLAIM: u64 = 2 * 86_400;
/// How often a page held by another program is tried again, and how long
/// apart: another Sue reads a big page for seconds before it replaces it.
const TRIES: u32 = 25;
const WAIT: Duration = Duration::from_millis(200);

/// A folder several people work in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedFolder {
    root: PathBuf,
}

/// Who saves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Me {
    /// The person's name.
    pub person: String,
    /// The computer's.
    pub computer: String,
    /// What this computer's clock says, in seconds since 1970.
    pub clock: u64,
}

/// A page file as it lies in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PageFile {
    /// Whole as far as its parts tell, and what it says about itself, if
    /// Sue numbered it.
    Whole(Option<Saved>),
    /// Half a file: still on its way, or broken.
    Broken,
    /// None there.
    Missing,
}

/// A page of the folder.
#[derive(Clone, Debug)]
pub struct Page {
    /// Its file.
    pub path: PathBuf,
    /// What it is called: the file name without its ending.
    pub name: String,
    /// The state of its file.
    pub file: PageFile,
    /// When its file changed, in seconds since 1970.
    pub modified: u64,
    /// What it tells of its cuts ([`put_card`]).
    pub card: Option<Value>,
}

/// An earlier version of a page.
#[derive(Clone, Debug)]
pub struct Earlier {
    /// The file that holds it.
    pub path: PathBuf,
    /// What it says about itself.
    pub saved: Saved,
    /// When it was saved, in seconds since 1970.
    pub at: u64,
}

/// Where a save went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The file that holds it now.
    pub path: PathBuf,
    /// What that file holds.
    pub stamp: Option<Stamp>,
    /// Set when the page's own file was somebody else's by then and this
    /// save got one beside it: who saved the page (empty: unknown).
    pub beside: Option<String>,
}

/// What a look at a page found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// What the page's file says now, if it is whole and numbered.
    pub saved: Option<Saved>,
    /// The page's file is there and is not whole.
    pub broken: bool,
    /// A version made from the page that did not reach its file yet.
    pub newer: Option<Saved>,
    /// Versions made beside the page that have no file of their own yet.
    pub apart: Vec<Saved>,
}

/// Every version in the folder, read once for a look at many pages.
#[derive(Clone, Debug, Default)]
pub struct Versions(Vec<Kept>);

/// A file in `versions/`.
#[derive(Clone, Debug)]
struct Kept {
    path: PathBuf,
    /// The page it was saved as.
    stem: String,
    version: Version,
    modified: u64,
}

/// What the window of a shared folder asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedAsk {
    /// To be opened: at the folder of the open project, else the last one.
    Window,
    /// Another folder.
    Choose,
    /// To make this folder a shared one.
    Begin(PathBuf),
    /// To put the open project into this folder, a file for each page.
    PutIn(PathBuf),
    /// A new cut like the open one, as a file of its own beside it.
    NewCut,
    /// This page.
    Open(PathBuf),
    /// This page, though somebody has it open.
    OpenAnyway(PathBuf),
    /// The earlier versions of this page.
    Earlier(PathBuf),
    /// To go back to an earlier version of a page.
    GoBack {
        /// The page.
        page: PathBuf,
        /// The file of the version.
        version: PathBuf,
    },
}

/// How a save writes one file: to the path, over exactly the content
/// given, or only if nothing is there. Fails with
/// [`io::ErrorKind::AlreadyExists`] when that is not what it finds.
pub type Write<'a> = dyn Fn(&Path, Option<Stamp>, &SueFile) -> io::Result<Option<Stamp>> + 'a;

/// `true` where Sue can work in a shared folder: not in a browser, not on
/// a phone or tablet, whose files have no folder others see.
#[must_use]
pub fn possible() -> bool {
    project::tracked(Path::new("page.sue"))
}

/// As [`Write`], of one page that is known already.
type WriteIt<'a> = dyn Fn(&Path, Option<Stamp>) -> io::Result<Option<Stamp>> + 'a;

fn changed(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::AlreadyExists
}

/// Another program has its hand on the file.
fn busy(error: &io::Error) -> bool {
    fs::in_use(error) || error.kind() == io::ErrorKind::PermissionDenied
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

fn is_project(name: &str) -> bool {
    !name.starts_with('.')
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sue"))
}

fn seconds(entry: &DirEntryInfo) -> u64 {
    entry
        .modified
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |time| time.as_secs())
}

/// `person` as part of a file name on any system.
#[must_use]
pub fn for_file_name(person: &str) -> String {
    let clean: String = person
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*()"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_matches(['.', ' ']);
    if clean.is_empty() {
        tr!("person-unnamed")
    } else {
        clean.to_owned()
    }
}

/// The page `stem` is a named copy of, when it is one of `person`'s.
fn page_of_copy<'a>(stem: &'a str, person: &str) -> &'a str {
    let page = stem
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once(" ("))
        .filter(|(_, named)| {
            named.strip_prefix(person).is_some_and(|rest| {
                rest.is_empty()
                    || rest
                        .strip_prefix(' ')
                        .is_some_and(|number| number.parse::<u32>().is_ok())
            })
        });
    page.map_or(stem, |(page, _)| page)
}

/// Reads what the file at `path` says, without its drawing.
#[must_use]
pub fn peek(path: &Path) -> PageFile {
    front(path).0
}

/// As [`peek`], and what the page tells of its cuts.
fn front(path: &Path) -> (PageFile, Option<Value>) {
    let mut file = match fs::open(path) {
        Ok(file) => io::BufReader::new(file),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (PageFile::Missing, None),
        Err(_) => return (PageFile::Broken, None),
    };
    let Ok(directory) = SueFile::scan(&mut file) else {
        return (PageFile::Broken, None);
    };
    let Some(meta) = directory.chunk(META) else {
        return (PageFile::Whole(None), None);
    };
    let Ok(chunk) = sue_core::file::Directory::read(&mut file, meta) else {
        return (PageFile::Broken, None);
    };
    let mut only = SueFile::new();
    only.set(chunk);
    let card = only
        .meta()
        .ok()
        .and_then(|mut meta| meta.remove(history::CARD));
    (PageFile::Whole(Saved::of(&only)), card)
}

/// Writes into `file` what it tells of its cuts, for the lists of the
/// others. [`Saved::take_out`] takes it out again.
pub fn put_card(file: &mut SueFile, card: Value) {
    if let Ok(mut meta) = file.meta() {
        meta.set(history::CARD, card);
        file.set_meta(&meta);
    }
}

/// The whole file at `path`, read and checked: its bytes and what they
/// say. Nothing when it is missing or broken anywhere.
#[must_use]
pub fn read_whole(path: &Path) -> Option<(Vec<u8>, SueFile, Saved)> {
    let bytes = fs::read(path).ok()?;
    let file = SueFile::from_bytes(&bytes).ok()?;
    let saved = Saved::of_opened(&file, &bytes);
    Some((bytes, file, saved))
}

impl SharedFolder {
    /// The shared folder `page` lies in, if it lies in one. Only where a
    /// file has a place of its own that stays: not in a browser, not in an
    /// app's sandbox.
    #[must_use]
    pub fn of(page: &Path) -> Option<Self> {
        Self::at(page.parent()?).filter(|_| project::tracked(page))
    }

    /// The shared folder at `root`, if it is one.
    #[must_use]
    pub fn at(root: &Path) -> Option<Self> {
        fs::is_dir(root.join(HOME)).then(|| Self {
            root: root.to_path_buf(),
        })
    }

    /// Makes `root` a shared folder. What is in it stays.
    ///
    /// # Errors
    /// The file system's.
    pub fn begin(root: &Path) -> io::Result<Self> {
        for inside in [VERSIONS, OPEN] {
            fs::create_dir_all(root.join(HOME).join(inside))?;
        }
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    /// Where it is.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Its pages, in reading order: `Page 9` before `Page 10`.
    ///
    /// # Errors
    /// The file system's, such as a drive that is not there.
    pub fn pages(&self) -> io::Result<Vec<Page>> {
        self.pages_at(None)
    }

    /// The page `only`, or all of them. Each is opened for what it says.
    fn pages_at(&self, only: Option<&Path>) -> io::Result<Vec<Page>> {
        let mut pages: Vec<Page> = fs::list_dir(&self.root, false)?
            .into_iter()
            .filter(|entry| !entry.is_dir && is_project(&entry.name))
            .filter(|entry| only.is_none_or(|only| only == entry.path))
            .map(|entry| {
                let (file, card) = front(&entry.path);
                Page {
                    name: stem_of(&entry.path),
                    modified: seconds(&entry),
                    path: entry.path,
                    file,
                    card,
                }
            })
            .collect();
        pages.sort_by_cached_key(|page| reading_key(&page.name));
        Ok(pages)
    }

    fn inside(&self, what: &str) -> PathBuf {
        self.root.join(HOME).join(what)
    }

    /// Every version there is, of all pages.
    ///
    /// # Errors
    /// The file system's.
    pub fn versions(&self) -> io::Result<Versions> {
        let entries = match fs::list_dir(&self.inside(VERSIONS), false) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let versions = entries
            .into_iter()
            .filter(|entry| !entry.is_dir && is_project(&entry.name))
            .filter_map(|entry| {
                let name = stem_of(&entry.path);
                let (stem, version) = name.rsplit_once(' ')?;
                Some(Kept {
                    stem: stem.to_owned(),
                    version: Version::parse(version)?,
                    modified: seconds(&entry),
                    path: entry.path,
                })
            })
            .collect();
        Ok(Versions(versions))
    }

    fn version_path(&self, stem: &str, version: &Version) -> PathBuf {
        self.inside(VERSIONS).join(format!("{stem} {version}.sue"))
    }

    // ----- Saving ----------------------------------------------------------

    /// Saves `file` as the page at `path`, which held `expected` when it
    /// was opened or last saved (nothing: the page is new). `file` says
    /// what it was made from ([`Saved::put`]); this makes it `version`.
    ///
    /// The whole save is in `versions/` before the page's file is touched,
    /// and the page's file is replaced only while it still holds
    /// `expected`. Otherwise the save goes beside it.
    ///
    /// # Errors
    /// The file system's. What was there before is still there.
    pub fn save(
        &self,
        path: &Path,
        file: &mut SueFile,
        expected: Option<Stamp>,
        me: &Me,
        version: Version,
        write: &Write<'_>,
    ) -> io::Result<Written> {
        let stem = stem_of(path);
        let before = Saved::of(file);
        let replaced = match expected {
            Some(stamp) => self.keep_replaced(path, &stem, stamp, before.as_ref())?,
            None => None,
        };
        let mut history = before
            .as_ref()
            .map(|saved| saved.history.clone())
            .unwrap_or_default();
        if let Some(replaced) = &replaced {
            history.join(replaced);
        }
        history.add(&version);
        let saved = Saved {
            version,
            history,
            person: me.person.clone(),
            computer: me.computer.clone(),
            at: me.clock,
        };
        saved.put(file);
        if let Err(error) = write(&self.version_path(&stem, &saved.version), None, file) {
            // The file is not that version, then.
            match before {
                Some(before) => before.put(file),
                None => Saved::take_out(file),
            }
            return Err(error);
        }

        let mut expected = expected;
        let mut attempt = 0;
        loop {
            attempt += 1;
            let error = match write(path, expected, file) {
                Ok(stamp) => {
                    self.thin_out(&stem, &saved);
                    return Ok(Written {
                        path: path.to_path_buf(),
                        stamp,
                        beside: None,
                    });
                }
                Err(error) => error,
            };
            if !changed(&error) && !busy(&error) {
                return Err(error);
            }
            match content(path) {
                // Taken away: there is nothing to replace.
                Ok(None) if expected.is_some() && attempt < TRIES => expected = None,
                Ok(now) if changed(&error) && now.is_some() && now != expected => {
                    // Another Sue found this very version and put it there.
                    if matches!(peek(path), PageFile::Whole(Some(there))
                        if there.version == saved.version)
                    {
                        return Ok(Written {
                            path: path.to_path_buf(),
                            stamp: now,
                            beside: None,
                        });
                    }
                    // Somebody else's now.
                    break;
                }
                // Held by another program for a moment: a service that
                // reads it, a virus scanner.
                _ if attempt < TRIES => std::thread::sleep(WAIT),
                _ if changed(&error) => {
                    return Err(io::Error::new(io::ErrorKind::ResourceBusy, error));
                }
                _ => return Err(error),
            }
        }

        let theirs = match peek(path) {
            PageFile::Whole(Some(theirs)) => theirs.person,
            _ => String::new(),
        };
        let (path, stamp) =
            self.beside(&stem, &saved, &|path, expected| write(path, expected, file))?;
        Ok(Written {
            path,
            stamp,
            beside: Some(theirs),
        })
    }

    /// Sees that what a save is about to replace is in `versions/`: a page
    /// put here by hand is not, nor one whose version was thinned out while
    /// this Sue had it open. Returns the history of a page the save was not
    /// made from (one chosen in Save As), which it now follows.
    fn keep_replaced(
        &self,
        path: &Path,
        stem: &str,
        stamp: Stamp,
        base: Option<&Saved>,
    ) -> io::Result<Option<History>> {
        if let (Some(base), PageFile::Whole(Some(there))) = (base, peek(path))
            && base.version == there.version
            && self
                .versions()?
                .0
                .iter()
                .any(|kept| kept.version == there.version)
        {
            return Ok(None);
        }
        // Not what the save replaces: it finds that out itself.
        let Some(bytes) = fs::read(path)
            .ok()
            .filter(|bytes| Stamp::of_bytes(bytes) == stamp)
        else {
            return Ok(None);
        };
        let there = SueFile::from_bytes(&bytes).map_or_else(
            |_| Saved::of_content(&bytes),
            |file| Saved::of_opened(&file, &bytes),
        );
        match fs::write_new(&self.version_path(stem, &there.version), &bytes) {
            Err(error) if !changed(&error) => Err(error),
            _ => Ok(Some(there.history)),
        }
    }

    /// Writes `saved` as a file of its own beside the page `stem`, named
    /// after who saved it. Never over a file that holds anything `saved`
    /// does not.
    fn beside(
        &self,
        stem: &str,
        saved: &Saved,
        write: &WriteIt<'_>,
    ) -> io::Result<(PathBuf, Option<Stamp>)> {
        let person = for_file_name(&saved.person);
        let page = page_of_copy(stem, &person);
        let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
        for number in 1..1000 {
            let name = if number == 1 {
                format!("{page} ({person}).sue")
            } else {
                format!("{page} ({person} {number}).sue")
            };
            let target = self.root.join(name);
            let expected = match fs::read(&target) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(_) => continue,
                Ok(bytes) => {
                    let there = SueFile::from_bytes(&bytes)
                        .ok()
                        .map(|file| Saved::of_opened(&file, &bytes));
                    let stamp = Stamp::of_bytes(&bytes);
                    match there {
                        // Another Sue was faster with the same version.
                        Some(there) if there.version == saved.version => {
                            self.hand_over(&saved.version, stem, &stem_of(&target));
                            return Ok((target, Some(stamp)));
                        }
                        Some(there) if saved.history.holds_all(&there.history) => Some(stamp),
                        _ => continue,
                    }
                }
            };
            match write(&target, expected) {
                Ok(stamp) => {
                    self.hand_over(&saved.version, stem, &stem_of(&target));
                    return Ok((target, stamp));
                }
                Err(error) if changed(&error) => last = error,
                Err(error) => return Err(error),
            }
        }
        Err(last)
    }

    /// Counts `version` of the page `from` to the page `to` from now on:
    /// that is the file that holds it.
    fn hand_over(&self, version: &Version, from: &str, to: &str) {
        if from != to {
            // Left where it is, it is found again and handed over then.
            let _ = fs::rename(
                self.version_path(from, version),
                self.version_path(to, version),
            );
        }
    }

    /// Takes old versions of the page `stem` away. Only ones the page was
    /// made from: a version that stands for work of its own always stays.
    fn thin_out(&self, stem: &str, present: &Saved) {
        let Ok(versions) = self.versions() else {
            return;
        };
        let mut old: Vec<Kept> = versions
            .0
            .into_iter()
            .filter(|kept| {
                kept.stem == stem
                    && kept.version != present.version
                    && present.history.holds(&kept.version)
            })
            .collect();
        old.sort_by_key(|kept| std::cmp::Reverse((kept.modified, kept.version.number)));
        let mut days = HashSet::new();
        for kept in old.into_iter().skip(NEWEST) {
            let last_of_a_day = days.len() < DAYS && days.insert(kept.modified / 86_400);
            if !last_of_a_day {
                let _ = fs::remove_file(&kept.path);
            }
        }
    }

    // ----- Looking ---------------------------------------------------------

    /// Looks at the page at `path` among `versions`. Changes nothing.
    #[must_use]
    pub fn look(&self, versions: &Versions, path: &Path) -> Look {
        let mut look = Look::default();
        let stem = stem_of(path);
        let mut present = match peek(path) {
            PageFile::Whole(saved) => saved,
            PageFile::Broken => {
                look.broken = true;
                return look;
            }
            // Deleted, or not here yet.
            PageFile::Missing => return look,
        };
        let mine = || versions.0.iter().filter(|kept| kept.stem == stem);
        if present.is_none() && mine().next().is_some() {
            let Some((_, _, saved)) = read_whole(path) else {
                look.broken = true;
                return look;
            };
            present = Some(saved);
        }
        let Some(present) = present else {
            return look;
        };
        // The last version of every opening the page was not made from.
        let mut heads: HashMap<&str, &Kept> = HashMap::new();
        for kept in mine().filter(|kept| !present.history.holds(&kept.version)) {
            let head = heads.entry(&kept.version.by).or_insert(kept);
            if head.version.number < kept.version.number {
                *head = kept;
            }
        }
        // Only what can be read: the rest is still on its way.
        let mut heads: Vec<Saved> = heads
            .into_values()
            .filter_map(|kept| match peek(&kept.path) {
                PageFile::Whole(Some(saved)) => (saved.version == kept.version).then_some(saved),
                PageFile::Whole(None) => Some(Saved::plain(kept.version.clone())),
                _ => None,
            })
            .collect();
        // Of two that follow each other the later one stands for both.
        let all = heads.clone();
        heads.retain(|saved| {
            !all.iter()
                .any(|other| other.version != saved.version && other.history.holds(&saved.version))
        });
        heads.sort_by(|a, b| a.version.cmp(&b.version));
        let (newer, apart): (Vec<_>, Vec<_>) = heads
            .into_iter()
            .partition(|saved| saved.history.holds(&present.version));
        look.newer = newer.into_iter().max_by_key(|saved| saved.history.saves());
        look.apart = apart;
        look.saved = Some(present);
        look
    }

    /// Puts right what `look` found at the page at `path`: gives its newest
    /// version its file back, and each version made beside it a file of its
    /// own, named after who saved it. Only those `due` says yes to: a cloud
    /// folder may still be bringing the rest. Returns whose versions got a
    /// file of their own, and the file's name.
    ///
    /// # Errors
    /// The file system's.
    pub fn mend(
        &self,
        path: &Path,
        look: &Look,
        due: &dyn Fn(&Version) -> bool,
    ) -> io::Result<Vec<(String, String)>> {
        let stem = stem_of(path);
        let whole = |saved: &Saved| {
            read_whole(&self.version_path(&stem, &saved.version)).map(|(bytes, _, _)| bytes)
        };
        if let (Some(newer), Some(present)) = (&look.newer, &look.saved)
            && due(&newer.version)
            && let Some(bytes) = whole(newer)
            && let Some((there, _, saved)) = read_whole(path)
            && saved.version == present.version
        {
            let there = Some(Stamp::of_bytes(&there));
            match project::write_if_unchanged(path, there, &bytes) {
                Err(error) if !changed(&error) && !busy(&error) => return Err(error),
                // Somebody was faster, or has it in hand: looked at again.
                _ => {}
            }
        }
        let mut made = Vec::new();
        for apart in look.apart.iter().filter(|saved| due(&saved.version)) {
            let holds = |page: &Page| matches!(&page.file, PageFile::Whole(Some(saved)) if saved.history.holds(&apart.version));
            if let Some(page) = self.pages()?.into_iter().find(holds) {
                self.hand_over(&apart.version, &stem, &page.name);
                continue;
            }
            let Some(bytes) = whole(apart) else {
                continue;
            };
            let (target, _) = self.beside(&stem, apart, &|target, expected| {
                project::write_if_unchanged(target, expected, &bytes)
                    .map(|()| Some(Stamp::of_bytes(&bytes)))
            })?;
            made.push((apart.person.clone(), stem_of(&target)));
        }
        Ok(made)
    }

    /// The earlier versions of the page at `path`, the latest first: what
    /// it was made from, and other saves under its name.
    ///
    /// # Errors
    /// The file system's.
    pub fn earlier(&self, path: &Path) -> io::Result<Vec<Earlier>> {
        let stem = stem_of(path);
        let present = match peek(path) {
            PageFile::Whole(saved) => saved,
            _ => None,
        };
        let mut found: Vec<Earlier> = self
            .versions()?
            .0
            .into_iter()
            .filter(|kept| {
                let past = present
                    .as_ref()
                    .is_some_and(|saved| saved.history.holds(&kept.version));
                kept.stem == stem || past
            })
            .filter(|kept| {
                present
                    .as_ref()
                    .is_none_or(|saved| saved.version != kept.version)
            })
            .filter_map(|kept| {
                let saved = match peek(&kept.path) {
                    PageFile::Whole(Some(saved)) => saved,
                    // One kept from before the folder was shared.
                    PageFile::Whole(None) => Saved::plain(kept.version.clone()),
                    _ => return None,
                };
                Some(Earlier {
                    at: if saved.at > 0 {
                        saved.at
                    } else {
                        kept.modified
                    },
                    path: kept.path,
                    saved,
                })
            })
            .collect();
        found.sort_by(|a, b| {
            let rank = |one: &Earlier| (one.saved.history.saves(), one.at);
            rank(b).cmp(&rank(a))
        });
        Ok(found)
    }

    /// The version in `version` as the next state of the page at `path`:
    /// its content, made from everything the page and it were made from,
    /// and what the page's file holds now. Saved, it takes the page's
    /// place like any other save.
    ///
    /// # Errors
    /// Why the version cannot be read.
    pub fn go_back(&self, path: &Path, version: &Path) -> Result<(SueFile, Option<Stamp>), String> {
        let bytes = fs::read(version).map_err(|error| error.to_string())?;
        let mut file = SueFile::from_bytes(&bytes).map_err(|error| error.to_string())?;
        let mut saved = Saved::of_opened(&file, &bytes);
        let present = fs::read(path).ok();
        if let Some(there) = &present
            && let Ok(now) = SueFile::from_bytes(there)
        {
            let now = Saved::of_opened(&now, there);
            saved.history.join(&now.history);
            saved.version = now.version;
        }
        saved.put(&mut file);
        Ok((file, present.map(|bytes| Stamp::of_bytes(&bytes))))
    }

    // ----- Who is here -----------------------------------------------------

    fn claim_path(&self, session: &str) -> PathBuf {
        self.inside(OPEN).join(format!("{session}.txt"))
    }

    /// Says that a page is open, or still is.
    ///
    /// # Errors
    /// The file system's.
    pub fn claim(&self, claim: &Claim) -> io::Result<()> {
        fs::write_atomic(&self.claim_path(&claim.session), claim.text().as_bytes())
    }

    /// Says that the page of `session` is open no more.
    pub fn let_go(&self, session: &str) {
        // Left behind, it goes stale by itself.
        let _ = fs::remove_file(self.claim_path(session));
    }

    /// Every claim in the folder, also of computers that are gone
    /// ([`Presence`] tells them apart). Files left behind days ago are
    /// taken away.
    ///
    /// # Errors
    /// The file system's.
    pub fn claims(&self, clock: u64) -> io::Result<Vec<ClaimSeen>> {
        let entries = match fs::list_dir(&self.inside(OPEN), false) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let mut found = Vec::new();
        for entry in entries {
            let Some(session) = entry.name.strip_suffix(".txt") else {
                continue;
            };
            let Some(claim) = fs::read_to_string(&entry.path)
                .ok()
                .and_then(|text| Claim::read(session, &text))
            else {
                continue;
            };
            let modified = seconds(&entry);
            let old = |then: u64| clock.saturating_sub(then) > FORGET_CLAIM;
            if old(modified) && old(claim.beat) {
                let _ = fs::remove_file(&entry.path);
                continue;
            }
            found.push(ClaimSeen {
                claim,
                modified: (modified > 0).then_some(modified),
            });
        }
        Ok(found)
    }
}

/// What is at `path` now; nothing when no file is there.
fn content(path: &Path) -> io::Result<Option<Stamp>> {
    Destination::capture(path)?.fingerprint(path, || Ok(()))
}

/// Sorts names as people count: digits by their number.
fn reading_key(name: &str) -> Vec<(String, u64)> {
    let mut key = Vec::new();
    let mut rest = name;
    while !rest.is_empty() {
        let words = rest
            .find(|c: char| c.is_ascii_digit())
            .unwrap_or(rest.len());
        let (word, after) = rest.split_at(words);
        let digits = after
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(after.len());
        let (number, after) = after.split_at(digits);
        key.push((word.to_lowercase(), number.parse().unwrap_or(0)));
        rest = after;
    }
    key
}
