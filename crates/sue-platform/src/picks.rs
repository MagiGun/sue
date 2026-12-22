//! File picks on phones and tablets, where the system's own pickers run
//! beside Sue and answer later, and people's files live in places Sue
//! reaches only through them (Android's documents, iOS's Files).
//!
//! Sue works with paths, so a chosen file is staged in Sue's cache: an
//! opened document is copied there and the copy's path is the answer,
//! and a file to save gets a path there whose writes [`Picker::deliver`]
//! hands back to the place the person chose. Everything that touches the
//! system goes through [`System`], so the whole flow runs headless in
//! tests with a stand-in.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use crate::os::{PickNews, Picking, ShownPlace};

#[cfg_attr(
    target_os = "ios",
    allow(
        dead_code,
        reason = "iOS uses the export picker, not document writeback"
    )
)]
pub(crate) mod project;

/// What a picker is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A file to open.
    Open,
    /// Where to save a file.
    Save,
    /// A folder.
    Folder,
}

/// How a system picker answered. A place is the system's own name for
/// a document or folder: an Android content URI, or a path on iOS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// The person chose this place.
    Chosen(String),
    /// The picker closed without a choice.
    Cancelled,
    /// The picker could not be shown or answer.
    Failed(String),
}

/// The system's own pickers and documents, as the [`Picker`] uses them.
/// `show`, `export` and `answer` run on the thread that polls; the
/// copies run on worker threads.
pub(crate) trait System: Send + Sync + 'static {
    /// Saving asks where first (Android); otherwise the file is written
    /// first and then offered to the export picker (iOS).
    const SAVE_ASKS_FIRST: bool;
    /// A chosen folder is a path Sue writes in directly (iOS), not a
    /// place to make documents in (Android).
    const FOLDERS_ARE_PATHS: bool;
    /// Writes to an opened document's copy go back to the document
    /// (Android); otherwise an opened file is only a copy (iOS).
    const WRITES_BACK: bool;

    /// Shows the picker; its answer comes from [`System::answer`].
    fn show(&self, kind: Kind, extensions: &[String], file_name: &str) -> Result<(), String>;

    /// The shown picker's answer, once it closed.
    fn answer(&self) -> Option<Answer>;

    /// The name the place shows people, e.g. `Picture.png`.
    fn name(&self, place: &str) -> String;

    /// The folder the place is in, as people know it, where the system
    /// can say (e.g. `Download`).
    fn folder(&self, place: &str) -> Option<String> {
        let _ = place;
        None
    }

    /// Copies the document at `place` into `file`.
    fn copy_in(&self, place: &str, file: &Path) -> Result<(), String>;

    /// Writes `file` over the document at `place`.
    fn copy_out(&self, file: &Path, place: &str) -> Result<(), String>;

    /// Makes a document called `name` in the folder at `place`; its
    /// own place.
    fn create_in(&self, folder: &str, name: &str) -> Result<String, String> {
        let _ = (folder, name);
        Err("this system makes no documents in folders".to_owned())
    }

    /// The documents right inside the folder at `place`, folders left
    /// out: each one's place and name.
    fn list_in(&self, folder: &str) -> Result<Vec<(String, String)>, String> {
        let _ = folder;
        Ok(Vec::new())
    }

    /// Offers `file` to the export picker; its answer comes from
    /// [`System::answer`].
    fn export(&self, file: &Path) -> Result<(), String> {
        let _ = file;
        Err("this system has no export picker".to_owned())
    }
}

/// The most files of a chosen folder copied into Sue's cache.
const FOLDER_FILES: usize = 500;

/// Where a staged file is handed back to.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// Written over this document.
    Document(String),
    /// Each file made inside becomes a document in this folder.
    Folder(String),
    /// Offered to the export picker once written.
    Export,
}

/// What a staged file's handover does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// Writes over this document.
    Document(String),
    /// Makes a document called `name` in this folder.
    NewIn { folder: String, name: String },
    /// Offers the file to the export picker.
    Export,
}

/// A file's size and time of change, to tell when it was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
}

fn stamp(path: &Path) -> Option<Stamp> {
    fs::metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|meta| Stamp {
            len: meta.len(),
            modified: meta.modified().ok(),
        })
}

/// A name a document shows, made safe as one file name in a folder.
fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|ch| {
            if ch == '/' || ch == '\\' || ch.is_control() {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name.trim();
    if name.is_empty() || name.chars().all(|ch| ch == '.') {
        "file".to_owned()
    } else {
        name.to_owned()
    }
}

/// The files in Sue's cache that stand for places the person chose.
struct Staging {
    root: PathBuf,
    next: u64,
    kept: Vec<(PathBuf, Place)>,
    /// What each kept path stands for, as people chose it.
    shown: HashMap<PathBuf, ShownPlace>,
    stamps: HashMap<PathBuf, Stamp>,
    /// Files in a chosen folder, with the documents made for them.
    made: HashMap<PathBuf, String>,
    /// Files being handed back right now.
    away: HashSet<PathBuf>,
    /// The same document can be picked into more than one staging slot.
    publishing: HashSet<String>,
    /// Project destinations from a prior session, inactive until refreshed.
    restored: HashMap<PathBuf, String>,
}

impl Staging {
    /// Clean transient exports separately from recent project documents.
    fn new(root: PathBuf, writes_back: bool) -> Self {
        let _ = fs::remove_dir_all(if writes_back {
            root.join("session")
        } else {
            root.clone()
        });
        let mut staging = Self {
            root,
            next: u64::try_from(crate::time::since_epoch().as_millis()).unwrap_or_default(),
            kept: Vec::new(),
            shown: HashMap::new(),
            stamps: HashMap::new(),
            made: HashMap::new(),
            away: HashSet::new(),
            publishing: HashSet::new(),
            restored: HashMap::new(),
        };
        if writes_back {
            staging.restore_projects();
        }
        staging
    }

    /// A fresh path for a file called `name`, in a folder of its own so
    /// that it keeps its name.
    fn slot(&mut self, name: &str) -> io::Result<PathBuf> {
        self.next += 1;
        let dir = self.root.join("session").join(self.next.to_string());
        fs::create_dir_all(&dir)?;
        Ok(dir.join(file_name(name)))
    }

    /// Hands writes to `path` (a file, or each file in a folder) back to
    /// `place` from now on; `shown` is what people chose.
    fn keep(&mut self, path: PathBuf, place: Place, shown: ShownPlace) {
        self.restored.remove(&path);
        let files = match place {
            Place::Folder(_) => Self::files_in(&path),
            Place::Document(_) | Place::Export => vec![path.clone()],
        };
        for file in files {
            if let Some(now) = stamp(&file) {
                self.stamps.insert(file, now);
            }
        }
        self.shown.insert(path.clone(), shown);
        self.kept.push((path, place));
    }

    /// What a kept path stands for, as people chose it; a file in a
    /// chosen folder is in that folder.
    fn shown(&self, path: &Path) -> Option<ShownPlace> {
        if let Some(shown) = self.shown.get(path) {
            return Some(shown.clone());
        }
        let folder = self.kept.iter().find_map(|(kept, place)| {
            (matches!(place, Place::Folder(_)) && Some(kept.as_path()) == path.parent())
                .then(|| self.shown.get(kept))
                .flatten()
        })?;
        Some(ShownPlace {
            name: shown(path),
            folder: Some(match &folder.folder {
                Some(outer) => format!("{outer}/{}", folder.name),
                None => folder.name.clone(),
            }),
        })
    }

    /// `true` for a path under the staging root that stands for nothing
    /// people chose, such as a new file beside an opened document's copy:
    /// nothing written there is handed back.
    fn strands(&self, path: &Path) -> bool {
        path.starts_with(&self.root) && self.shown(path).is_none()
    }

    /// The files right inside a folder, without hidden ones (a write in
    /// progress is a hidden temporary file, see `write_atomic`).
    fn files_in(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        files
    }

    /// The files written since they were last handed back, each marked
    /// away until [`Staging::landed`].
    fn changed(&mut self) -> Vec<(PathBuf, Target)> {
        let mut candidates = Vec::new();
        for (path, place) in &self.kept {
            match place {
                Place::Document(document) => {
                    candidates.push((path.clone(), Target::Document(document.clone())));
                }
                Place::Export => candidates.push((path.clone(), Target::Export)),
                Place::Folder(folder) => {
                    for file in Self::files_in(path) {
                        let target = match self.made.get(&file) {
                            Some(document) => Target::Document(document.clone()),
                            None => Target::NewIn {
                                folder: folder.clone(),
                                name: file
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_default(),
                            },
                        };
                        candidates.push((file, target));
                    }
                }
            }
        }
        candidates.retain(|(file, target)| {
            if self.away.contains(file)
                || matches!(target, Target::Document(uri) if self.publishing.contains(uri))
            {
                return false;
            }
            let Some(now) = stamp(file) else {
                return false;
            };
            if self.stamps.get(file) == Some(&now) {
                return false;
            }
            self.stamps.insert(file.clone(), now);
            self.away.insert(file.clone());
            if let Target::Document(uri) = target {
                self.publishing.insert(uri.clone());
            }
            true
        });
        candidates
    }

    /// A handover of `file` finished; `made` is the document made for it
    /// in a chosen folder.
    fn landed(&mut self, file: &Path, made: Option<String>) {
        self.away.remove(file);
        if !self.publishing.is_empty()
            && let Some(uri) = self.document(file).cloned()
        {
            self.publishing.remove(&uri);
        }
        if let Some(document) = made {
            self.made.insert(file.to_path_buf(), document);
        }
    }

    fn document(&self, file: &Path) -> Option<&String> {
        self.kept
            .iter()
            .find_map(|(path, place)| match place {
                Place::Document(uri) if path == file => Some(uri),
                _ => None,
            })
            .or_else(|| self.made.get(file))
    }
}

/// What a worker thread reports.
enum Landed {
    /// An opened document's copy is in place, or why not.
    Opened {
        file: PathBuf,
        place: String,
        shown: ShownPlace,
        result: Result<(), String>,
    },
    /// A staged file reached its place (with the document made for it).
    Delivered { file: PathBuf, made: Option<String> },
    /// A staged file could not reach its place.
    Undelivered { file: PathBuf, why: String },
    /// A chosen folder's files are copied into its staged folder: each
    /// with its document, and how many could not be read; or why not.
    Listed {
        dir: PathBuf,
        place: String,
        shown: ShownPlace,
        result: Result<(Vec<(PathBuf, String)>, usize), String>,
    },
}

/// What the picker is waiting for.
enum Asking {
    Pick(Kind),
    Export(PathBuf),
}

/// The picks of a phone or tablet: the open picker, the staged files and
/// the copies on their way.
pub(crate) struct Picker<S: System> {
    system: Arc<S>,
    staging: Staging,
    asking: Option<Asking>,
    exports: VecDeque<PathBuf>,
    flights: usize,
    send: Sender<Landed>,
    landed: Receiver<Landed>,
}

impl<S: System> Picker<S> {
    /// Picks through `system`, staging files under `root`.
    pub(crate) fn new(system: S, root: PathBuf) -> Self {
        let (send, landed) = channel();
        Self {
            system: Arc::new(system),
            staging: Staging::new(root, S::WRITES_BACK),
            asking: None,
            exports: VecDeque::new(),
            flights: 0,
            send,
            landed,
        }
    }

    /// Asks the system's picker; mostly the answer comes from
    /// [`Picker::poll`] later.
    pub(crate) fn show(&mut self, kind: Kind, extensions: &[String], file_name: &str) -> Picking {
        if self.refreshing() {
            return Picking::Failed("finish opening the project first".to_owned());
        }
        if kind == Kind::Save && !S::SAVE_ASKS_FIRST {
            return match self.staging.slot(file_name) {
                Ok(file) => {
                    let shown = ShownPlace {
                        name: shown(&file),
                        folder: None,
                    };
                    self.staging.keep(file.clone(), Place::Export, shown);
                    Picking::Chosen(file)
                }
                Err(error) => Picking::Failed(error.to_string()),
            };
        }
        if matches!(self.asking, Some(Asking::Export(_))) {
            return Picking::Failed("finish choosing where the last file goes first".to_owned());
        }
        // A new pick replaces one whose answer never came.
        match self.system.show(kind, extensions, file_name) {
            Ok(()) => {
                self.asking = Some(Asking::Pick(kind));
                Picking::Waiting
            }
            Err(why) => Picking::Failed(why),
        }
    }

    /// The picker's answer and the copies that finished since last time.
    pub(crate) fn poll(&mut self) -> Vec<PickNews> {
        let mut news = Vec::new();
        if self.asking.is_some()
            && let Some(answer) = self.system.answer()
            && let Some(asking) = self.asking.take()
        {
            self.answered(asking, answer, &mut news);
        }
        while let Ok(landed) = self.landed.try_recv() {
            self.flights = self.flights.saturating_sub(1);
            match landed {
                Landed::Opened {
                    file,
                    place,
                    shown,
                    result: Ok(()),
                } => {
                    // An opened file that is only a copy (iOS) stands for
                    // nothing people chose, so it shows its own path.
                    self.staging.away.remove(&file);
                    if S::WRITES_BACK {
                        self.staging
                            .keep(file.clone(), Place::Document(place), shown);
                    }
                    news.push(PickNews::Answered(Picking::Chosen(file)));
                }
                Landed::Opened {
                    file,
                    result: Err(why),
                    ..
                } => {
                    self.staging.away.remove(&file);
                    news.push(PickNews::Answered(Picking::Failed(why)));
                }
                Landed::Delivered { file, made } => self.staging.landed(&file, made),
                Landed::Undelivered { file, why } => {
                    let opening = self.staging.restored.contains_key(&file);
                    self.staging.landed(&file, None);
                    if opening {
                        news.push(PickNews::Answered(Picking::Failed(why)));
                        continue;
                    }
                    news.push(PickNews::Failed(format!(
                        "Cannot save {} where you chose: {why}",
                        shown(&file)
                    )));
                }
                Landed::Listed {
                    dir,
                    place,
                    shown,
                    result: Ok((copied, unread)),
                } => {
                    // A copied file written later goes back to its own
                    // document.
                    self.staging.made.extend(copied);
                    if unread > 0 {
                        news.push(PickNews::Failed(format!(
                            "{unread} files in {shown} could not be read"
                        )));
                    }
                    self.staging.keep(dir.clone(), Place::Folder(place), shown);
                    news.push(PickNews::Answered(Picking::Chosen(dir)));
                }
                Landed::Listed {
                    result: Err(why), ..
                } => news.push(PickNews::Answered(Picking::Failed(why))),
            }
        }
        self.next_export(&mut news);
        news
    }

    fn answered(&mut self, asking: Asking, answer: Answer, news: &mut Vec<PickNews>) {
        match (asking, answer) {
            (Asking::Pick(_), Answer::Cancelled) => {
                news.push(PickNews::Answered(Picking::Cancelled));
            }
            (Asking::Pick(_), Answer::Failed(why)) => {
                news.push(PickNews::Answered(Picking::Failed(why)));
            }
            (Asking::Pick(Kind::Open), Answer::Chosen(place)) => {
                let shown = self.chosen(&place);
                match self.document_slot(&shown.name, &place) {
                    Ok(file) => self.spawn(
                        move |system, file| {
                            let result = system.copy_in(&place, &file);
                            Landed::Opened {
                                file,
                                place,
                                shown,
                                result,
                            }
                        },
                        file,
                    ),
                    Err(error) => {
                        news.push(PickNews::Answered(Picking::Failed(error.to_string())));
                    }
                }
            }
            (Asking::Pick(Kind::Save), Answer::Chosen(place)) => {
                let shown = self.chosen(&place);
                let answer = match self.document_slot(&shown.name, &place) {
                    Ok(file) => {
                        self.staging
                            .keep(file.clone(), Place::Document(place), shown);
                        Picking::Chosen(file)
                    }
                    Err(error) => Picking::Failed(error.to_string()),
                };
                news.push(PickNews::Answered(answer));
            }
            (Asking::Pick(Kind::Folder), Answer::Chosen(place)) => {
                if S::FOLDERS_ARE_PATHS {
                    news.push(PickNews::Answered(Picking::Chosen(PathBuf::from(place))));
                    return;
                }
                // The folder's files are copied in first, so that what
                // reads the folder finds them.
                let shown = self.chosen(&place);
                match self.staging.slot(&shown.name).and_then(|dir| {
                    fs::create_dir_all(&dir)?;
                    Ok(dir)
                }) {
                    Ok(dir) => self.spawn(
                        move |system, dir| {
                            let result = system
                                .list_in(&place)
                                .map(|documents| copy_folder(system, &dir, documents));
                            Landed::Listed {
                                dir,
                                place,
                                shown,
                                result,
                            }
                        },
                        dir,
                    ),
                    Err(error) => {
                        news.push(PickNews::Answered(Picking::Failed(error.to_string())));
                    }
                }
            }
            (Asking::Export(file), answer) => {
                self.staging.landed(&file, None);
                match answer {
                    // From now on it reads as where it went.
                    Answer::Chosen(place) => {
                        let folder = self.system.folder(&place);
                        if let Some(shown) = self.staging.shown.get_mut(&file) {
                            shown.folder = folder;
                        }
                    }
                    Answer::Failed(why) => news.push(PickNews::Failed(format!(
                        "Cannot save {}: {why}",
                        shown(&file)
                    ))),
                    Answer::Cancelled => {}
                }
            }
        }
    }

    /// What people chose at `place`: its name and folder.
    fn chosen(&self, place: &str) -> ShownPlace {
        ShownPlace {
            name: self.system.name(place),
            folder: self.system.folder(place),
        }
    }

    /// What a staged path stands for, as people chose it: `None` for a
    /// path that is not one.
    pub(crate) fn shown(&self, path: &Path) -> Option<ShownPlace> {
        self.staging.shown(path)
    }

    /// `true` for a path in Sue's cache that stands for nothing people
    /// chose, so what is written there stays in the cache.
    pub(crate) fn strands(&self, path: &Path) -> bool {
        self.staging.strands(path)
    }

    /// Hands every staged file written since last time back to the place
    /// the person chose. Call it after writing.
    pub(crate) fn deliver(&mut self) {
        for (file, target) in self.staging.changed() {
            match target {
                Target::Export => self.exports.push_back(file),
                Target::Document(document) => self.spawn(
                    move |system, file| match system.copy_out(&file, &document) {
                        Ok(()) => Landed::Delivered { file, made: None },
                        Err(why) => Landed::Undelivered { file, why },
                    },
                    file,
                ),
                Target::NewIn { folder, name } => self.spawn(
                    move |system, file| {
                        let made = system.create_in(&folder, &name).and_then(|document| {
                            system.copy_out(&file, &document)?;
                            Ok(document)
                        });
                        match made {
                            Ok(document) => Landed::Delivered {
                                file,
                                made: Some(document),
                            },
                            Err(why) => Landed::Undelivered { file, why },
                        }
                    },
                    file,
                ),
            }
        }
    }

    /// `true` while a picker is open or a copy is on its way, so the
    /// caller keeps polling.
    pub(crate) fn busy(&self) -> bool {
        self.asking.is_some() || self.flights > 0 || !self.exports.is_empty()
    }

    /// Shows the export picker for the next written file, once no picker
    /// is open.
    fn next_export(&mut self, news: &mut Vec<PickNews>) {
        if self.asking.is_some() {
            return;
        }
        let Some(file) = self.exports.pop_front() else {
            return;
        };
        match self.system.export(&file) {
            Ok(()) => self.asking = Some(Asking::Export(file)),
            Err(why) => {
                self.staging.landed(&file, None);
                news.push(PickNews::Failed(format!(
                    "Cannot save {}: {why}",
                    shown(&file)
                )));
            }
        }
    }

    /// Runs a copy for `file` on a worker thread.
    fn spawn<F>(&mut self, work: F, file: PathBuf)
    where
        F: FnOnce(&S, PathBuf) -> Landed + Send + 'static,
    {
        let system = Arc::clone(&self.system);
        let send = self.send.clone();
        let job_file = file.clone();
        let spawned = std::thread::Builder::new()
            .name("sue-files".to_owned())
            .spawn(move || {
                let _ = send.send(work(&system, job_file));
            });
        match spawned {
            Ok(_) => self.flights += 1,
            Err(error) => {
                let _ = self.send.send(Landed::Undelivered {
                    file,
                    why: error.to_string(),
                });
                self.flights += 1;
            }
        }
    }
}

/// Copies a chosen folder's documents into its staged folder `dir`: the
/// files copied, each with its document, and how many could not be read.
/// Hidden files are left out, and a name met twice keeps its first file.
fn copy_folder<S: System>(
    system: &S,
    dir: &Path,
    documents: Vec<(String, String)>,
) -> (Vec<(PathBuf, String)>, usize) {
    let mut copied = Vec::new();
    let mut unread = 0;
    for (document, name) in documents.into_iter().take(FOLDER_FILES) {
        let name = file_name(&name);
        let file = dir.join(&name);
        if name.starts_with('.') || file.exists() {
            continue;
        }
        match system.copy_in(&document, &file) {
            Ok(()) => copied.push((file, document)),
            Err(_) => {
                let _ = fs::remove_file(&file);
                unread += 1;
            }
        }
    }
    (copied, unread)
}

/// The folder an Android document is in, read from its content URI where
/// the URI says it: the device's storage (`Download/Comics`) and the
/// Download folder. Other apps' documents (Google Drive, say) keep their
/// folders to themselves.
#[cfg_attr(
    not(target_os = "android"),
    allow(dead_code, reason = "Android's places; the tests read them everywhere")
)]
pub(crate) fn document_folder(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("content://")?;
    let (authority, rest) = rest.split_once('/')?;
    // `document/<id>`, `tree/<id>`, or a document in a tree:
    // `tree/<id>/document/<id>`. Ids are percent-encoded, slashes too.
    let parts: Vec<&str> = rest.split('/').collect();
    let id = parts
        .iter()
        .rposition(|part| *part == "document")
        .or_else(|| parts.iter().position(|part| *part == "tree"))
        .and_then(|at| parts.get(at + 1))?;
    let id = percent_decoded(id);
    let path = match authority {
        "com.android.externalstorage.documents" => {
            let (volume, path) = id.split_once(':')?;
            // The `home` volume is the Documents folder.
            if volume == "home" {
                format!("Documents/{path}")
            } else {
                path.to_owned()
            }
        }
        "com.android.providers.downloads.documents" => match id.strip_prefix("raw:") {
            Some(raw) => on_volume(raw).to_owned(),
            // The Download folder itself, or a download in it.
            None if id == "downloads" => return None,
            None => return Some("Download".to_owned()),
        },
        _ => return None,
    };
    let (folder, _) = path.trim_end_matches('/').rsplit_once('/')?;
    (!folder.is_empty()).then(|| folder.to_owned())
}

/// The folder a place in iOS's Files is in: the name of the folder that
/// holds it, unless that is the top of a place in Files (On My iPhone,
/// iCloud Drive), whose folder has an inner name.
#[cfg_attr(
    not(target_os = "ios"),
    allow(dead_code, reason = "iOS's places; the tests read them everywhere")
)]
pub(crate) fn files_folder(place: &str) -> Option<String> {
    let folder = Path::new(place).parent()?.file_name()?.to_string_lossy();
    (folder != "File Provider Storage" && !folder.contains('~')).then(|| folder.into_owned())
}

/// A path on an Android storage volume, from the volume's top, e.g.
/// `/storage/emulated/0/Download/a.png` is `Download/a.png`.
fn on_volume(path: &str) -> &str {
    if let Some(rest) = path.strip_prefix("/storage/emulated/") {
        return rest.split_once('/').map_or("", |(_, rest)| rest);
    }
    if let Some(rest) = path.strip_prefix("/storage/") {
        return rest.split_once('/').map_or("", |(_, rest)| rest);
    }
    path.strip_prefix("/sdcard/").unwrap_or(path)
}

/// `text` with its `%XX` escapes decoded.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let escape = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .filter(|hex| hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escape {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A staged file's name, for messages.
fn shown(file: &Path) -> String {
    file.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// The picker of this phone or tablet, once something used it.
#[cfg(any(target_os = "android", target_os = "ios"))]
static PICKER: std::sync::OnceLock<Arc<std::sync::Mutex<Picker<Native>>>> =
    std::sync::OnceLock::new();

/// The picker of this phone or tablet, staging in Sue's cache.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn native_state() -> &'static Arc<std::sync::Mutex<Picker<Native>>> {
    PICKER.get_or_init(|| {
        let root = crate::PlatformPaths::detect().map_or_else(
            |_| std::env::temp_dir().join("sue-picked"),
            |paths| paths.cache_dir.join("picked"),
        );
        Arc::new(std::sync::Mutex::new(Picker::new(Native::default(), root)))
    })
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn native() -> std::sync::MutexGuard<'static, Picker<Native>> {
    native_state()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a staged path stands for (see [`Picker::shown`]). A picker that
/// was never used staged nothing, so this does not start one.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn native_shown(path: &Path) -> Option<ShownPlace> {
    PICKER
        .get()?
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .shown(path)
}

/// Whether a write to `path` stays in Sue's cache (see
/// [`Picker::strands`]). A picker that was never used staged nothing.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub(crate) fn native_strands(path: &Path) -> bool {
    PICKER.get().is_some_and(|picker| {
        picker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .strands(path)
    })
}

#[cfg(target_os = "android")]
type Native = crate::android::Documents;
#[cfg(target_os = "ios")]
type Native = crate::ios::Files;

#[cfg(test)]
mod tests {
    use crate::time::Instant;
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;

    /// A stand-in for the system: documents are files under a folder,
    /// places are their paths, and the person's next answer is set by
    /// the test.
    #[derive(Default)]
    struct Stand {
        shown: Mutex<Vec<(Kind, Vec<String>, String)>>,
        exported: Mutex<Vec<PathBuf>>,
        next: Mutex<Option<Answer>>,
        hold: Mutex<Option<CopyGate>>,
    }

    struct CopyGate {
        started: Sender<()>,
        answer: Receiver<Result<(), String>>,
    }

    impl Stand {
        fn answer_with(&self, answer: Answer) {
            *self.next.lock().unwrap() = Some(answer);
        }

        fn hold_copy(&self) -> (Receiver<()>, Sender<Result<(), String>>) {
            let (started, wait) = channel();
            let (finish, answer) = channel();
            *self.hold.lock().unwrap() = Some(CopyGate { started, answer });
            (wait, finish)
        }
    }

    macro_rules! stand {
        ($name:ident, $asks_first:expr, $folders_are_paths:expr, $writes_back:expr) => {
            #[derive(Default)]
            struct $name(Stand);

            impl System for $name {
                const SAVE_ASKS_FIRST: bool = $asks_first;
                const FOLDERS_ARE_PATHS: bool = $folders_are_paths;
                const WRITES_BACK: bool = $writes_back;

                fn show(
                    &self,
                    kind: Kind,
                    extensions: &[String],
                    file_name: &str,
                ) -> Result<(), String> {
                    self.0.shown.lock().unwrap().push((
                        kind,
                        extensions.to_vec(),
                        file_name.to_owned(),
                    ));
                    Ok(())
                }

                fn answer(&self) -> Option<Answer> {
                    self.0.next.lock().unwrap().take()
                }

                fn name(&self, place: &str) -> String {
                    Path::new(place)
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                }

                fn folder(&self, place: &str) -> Option<String> {
                    Path::new(place)
                        .parent()
                        .and_then(Path::file_name)
                        .map(|name| name.to_string_lossy().into_owned())
                }

                fn copy_in(&self, place: &str, file: &Path) -> Result<(), String> {
                    fs::copy(place, file)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }

                fn copy_out(&self, file: &Path, place: &str) -> Result<(), String> {
                    if let Some(gate) = self.0.hold.lock().unwrap().take() {
                        gate.started.send(()).unwrap();
                        gate.answer.recv().unwrap()?;
                    }
                    fs::copy(file, place)
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }

                fn create_in(&self, folder: &str, name: &str) -> Result<String, String> {
                    let path = Path::new(folder).join(name);
                    fs::write(&path, b"").map_err(|error| error.to_string())?;
                    Ok(path.to_string_lossy().into_owned())
                }

                fn list_in(&self, folder: &str) -> Result<Vec<(String, String)>, String> {
                    let entries = fs::read_dir(folder).map_err(|error| error.to_string())?;
                    Ok(entries
                        .flatten()
                        .filter(|entry| entry.path().is_file())
                        .map(|entry| {
                            (
                                entry.path().to_string_lossy().into_owned(),
                                entry.file_name().to_string_lossy().into_owned(),
                            )
                        })
                        .collect())
                }

                fn export(&self, file: &Path) -> Result<(), String> {
                    self.0.exported.lock().unwrap().push(file.to_path_buf());
                    Ok(())
                }
            }
        };
    }

    stand!(Android, true, false, true);
    stand!(Ios, false, true, false);

    fn scratch(tag: &str) -> PathBuf {
        let unique = crate::time::system_now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("sue-picks-{tag}-{}-{unique}", std::process::id()));
        fs::create_dir_all(dir.join("documents")).unwrap();
        dir
    }

    /// Polls until the picker settles, gathering what it said.
    fn settle<S: System>(picker: &mut Picker<S>) -> Vec<PickNews> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut news = Vec::new();
        loop {
            news.extend(picker.poll());
            if picker.flights == 0 || Instant::now() > deadline {
                return news;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn chosen(news: &[PickNews]) -> PathBuf {
        match news {
            [PickNews::Answered(Picking::Chosen(path))] => path.clone(),
            other => panic!("expected one chosen path, got {other:?}"),
        }
    }

    /// Writes again with a different size, so the stamp surely changes.
    fn write(path: &Path, text: &str) {
        crate::write_atomic(path, text.as_bytes()).unwrap();
    }

    #[test]
    fn android_project_waits_for_the_provider_and_can_retry_a_failed_save() {
        let dir = scratch("project");
        let document = dir.join("documents").join("Panel.sue");
        fs::write(&document, b"original").unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(document.to_string_lossy().into_owned()));
        let file = chosen(&settle(&mut picker));
        let (waiting, finish) = picker.system.0.hold_copy();
        let picker = Arc::new(Mutex::new(picker));
        let saving = Arc::clone(&picker);
        let path = file.clone();
        let worker = std::thread::spawn(move || {
            project::save(&saving, &path, |out| out.write_all(b"revision"))
        });
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!worker.is_finished());
        assert_eq!(fs::read(&file).unwrap(), b"original");
        assert!(project::save(&picker, &file, |_| panic!("already saving")).is_err());
        picker.lock().unwrap().deliver();
        assert!(!picker.lock().unwrap().busy(), "no duplicate delivery");
        finish.send(Err("grant revoked".to_owned())).unwrap();
        assert!(worker.join().unwrap().is_err());
        assert_eq!(fs::read(&document).unwrap(), b"original");
        assert_eq!(fs::read(&file).unwrap(), b"original");
        assert!(
            project::save(&picker, &file, |out| {
                out.write_all(b"partial")?;
                Err(io::Error::other("disk full"))
            })
            .is_err()
        );
        assert_eq!(fs::read(&document).unwrap(), b"original");
        project::save(&picker, &file, |out| out.write_all(b"revision")).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"revision");
        assert_eq!(fs::read(&document).unwrap(), b"revision");
        picker.lock().unwrap().deliver();
        assert!(!picker.lock().unwrap().busy());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_timed_out_provider_keeps_its_reservation_until_it_stops() {
        let dir = scratch("timeout");
        let document = dir.join("documents").join("Page.sue");
        let mut picker = Picker::new(Android::default(), dir.join("cache"));
        picker.show(Kind::Save, &[], "Page.sue");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(document.to_string_lossy().into_owned()));
        let file = chosen(&picker.poll());
        let (waiting, finish) = picker.system.0.hold_copy();
        let picker = Arc::new(Mutex::new(picker));
        let result = project::save_with_timeout(
            &picker,
            &file,
            |out| out.write_all(b"page"),
            Duration::from_millis(30),
            false,
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        waiting.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(!file.exists());
        assert!(
            project::save(&picker, &file, |_| panic!("provider still owns this slot")).is_err()
        );
        finish.send(Err("cancelled".to_owned())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !picker.lock().unwrap().staging.publishing.is_empty() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        project::save_new(&picker, &file, |out| out.write_all(b"new")).unwrap();
        let conflict = project::save_new(&picker, &file, |_| panic!("existing file"));
        assert_eq!(conflict.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&file).unwrap(), b"new");
        assert_eq!(fs::read(&document).unwrap(), b"new");
        picker.lock().unwrap().deliver();
        assert!(!picker.lock().unwrap().busy());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_recent_projects_refresh_their_document_before_saving_again() {
        let dir = scratch("restart");
        let document = dir.join("documents").join("Story.SUE");
        let cache = dir.join("cache");
        let mut picker = Picker::new(Android::default(), cache.clone());
        picker.show(Kind::Save, &[], "Story.SUE");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(document.to_string_lossy().into_owned()));
        let file = chosen(&picker.poll());
        let picker = Arc::new(Mutex::new(picker));
        project::save(&picker, &file, |out| out.write_all(b"story")).unwrap();
        drop(picker);
        fs::write(&document, b"edited externally").unwrap();
        let mut restarted = Picker::new(Android::default(), cache.clone());
        restarted.deliver();
        assert!(!restarted.busy(), "no delivery on startup");
        assert_eq!(restarted.refresh_project(&file), Some(Picking::Waiting));
        assert_eq!(chosen(&settle(&mut restarted)), file);
        assert_eq!(fs::read(&file).unwrap(), b"edited externally");
        assert_eq!(restarted.refresh_project(&file), None);
        let picker = Arc::new(Mutex::new(restarted));
        project::save(&picker, &file, |out| out.write_all(b"saved again")).unwrap();
        assert_eq!(fs::read(&document).unwrap(), b"saved again");
        drop(picker);
        // An inaccessible document must not be silently replaced with the cache.
        fs::remove_file(&document).unwrap();
        let mut denied = Picker::new(Android::default(), cache);
        assert_eq!(denied.refresh_project(&file), Some(Picking::Waiting));
        assert!(matches!(
            settle(&mut denied).as_slice(),
            [PickNews::Answered(Picking::Failed(_))]
        ));
        assert_eq!(fs::read(&file).unwrap(), b"saved again");
        let picker = Arc::new(Mutex::new(denied));
        assert!(project::save(&picker, &file, |_| panic!("no grant")).is_err());
        assert!(!document.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_opens_a_copy_and_writes_it_back() {
        let dir = scratch("open");
        let document = dir.join("documents").join("Picture.png");
        fs::write(&document, b"pixels").unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));

        let asked = picker.show(Kind::Open, &["png".to_owned()], "");
        assert_eq!(asked, Picking::Waiting);
        assert!(picker.busy());
        assert!(picker.poll().is_empty(), "nothing until the person answers");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(document.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        assert_eq!(copy.file_name().unwrap(), "Picture.png");
        assert!(copy.starts_with(dir.join("cache")));
        assert_eq!(fs::read(&copy).unwrap(), b"pixels");
        assert!(!picker.busy());

        // Untouched, nothing goes back; a save goes back once.
        picker.deliver();
        assert!(!picker.busy());
        write(&copy, "pixels, painted");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(fs::read(&document).unwrap(), b"pixels, painted");
        picker.deliver();
        assert!(!picker.busy(), "written once, handed back once");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_asks_where_to_save_first() {
        let dir = scratch("save");
        let document = dir.join("documents").join("Novel (1).docx");
        fs::write(&document, b"").unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));

        assert_eq!(
            picker.show(Kind::Save, &["docx".to_owned()], "Novel.docx"),
            Picking::Waiting
        );
        assert_eq!(
            picker.system.0.shown.lock().unwrap()[0],
            (Kind::Save, vec!["docx".to_owned()], "Novel.docx".to_owned())
        );
        picker
            .system
            .0
            .answer_with(Answer::Chosen(document.to_string_lossy().into_owned()));
        let file = chosen(&picker.poll());
        // The name the system gave the document wins: it says the format.
        assert_eq!(file.file_name().unwrap(), "Novel (1).docx");

        write(&file, "chapter one");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(fs::read(&document).unwrap(), b"chapter one");
        // Saving again (Ctrl+S) writes the same path and goes back again.
        write(&file, "chapter one, two");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(fs::read(&document).unwrap(), b"chapter one, two");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_reads_and_makes_files_in_a_chosen_folder() {
        let dir = scratch("folder");
        let folder = dir.join("documents");
        fs::write(folder.join("Song.wav"), b"samples").unwrap();
        fs::create_dir(folder.join("Albums")).unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));

        assert_eq!(picker.show(Kind::Folder, &[], ""), Picking::Waiting);
        picker
            .system
            .0
            .answer_with(Answer::Chosen(folder.to_string_lossy().into_owned()));
        let staged = chosen(&settle(&mut picker));
        assert!(staged.is_dir());

        // What is in the folder is there to read, folders left out, and
        // untouched it goes nowhere.
        assert_eq!(fs::read(staged.join("Song.wav")).unwrap(), b"samples");
        assert!(!staged.join("Albums").exists());
        picker.deliver();
        assert!(!picker.busy());
        // Written, it goes back to its own document.
        write(&staged.join("Song.wav"), "samples, mixed");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(
            fs::read(folder.join("Song.wav")).unwrap(),
            b"samples, mixed"
        );

        write(&staged.join("a.jxl"), "one");
        fs::write(staged.join(".b.jxl.1.tmp"), b"half written").unwrap();
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(fs::read(folder.join("a.jxl")).unwrap(), b"one");
        assert!(
            !folder.join(".b.jxl.1.tmp").exists(),
            "temporary files stay"
        );

        // Written again, the same document is updated, not made twice.
        write(&staged.join("a.jxl"), "one again");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(fs::read(folder.join("a.jxl")).unwrap(), b"one again");
        // Song.wav, Albums and a.jxl: nothing made twice.
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cancelled_and_failed_picks_say_so() {
        let dir = scratch("cancel");
        let mut picker = Picker::new(Android::default(), dir.join("cache"));
        picker.show(Kind::Open, &[], "");
        picker.system.0.answer_with(Answer::Cancelled);
        assert_eq!(picker.poll(), [PickNews::Answered(Picking::Cancelled)]);
        assert!(!picker.busy());

        picker.show(Kind::Open, &[], "");
        let gone = dir.join("documents").join("gone.png");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(gone.to_string_lossy().into_owned()));
        assert!(matches!(
            settle(&mut picker).as_slice(),
            [PickNews::Answered(Picking::Failed(_))]
        ));

        // A copy that cannot reach its place is reported.
        picker.show(Kind::Save, &[], "x.png");
        let missing = dir.join("no such folder").join("x.png");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(missing.to_string_lossy().into_owned()));
        let file = chosen(&picker.poll());
        write(&file, "x");
        picker.deliver();
        assert!(matches!(
            settle(&mut picker).as_slice(),
            [PickNews::Failed(why)] if why.starts_with("Cannot save x.png")
        ));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ios_saves_first_and_then_offers_the_export_picker() {
        let dir = scratch("ios");
        let mut picker = Picker::new(Ios::default(), dir.join("cache"));

        let Picking::Chosen(file) = picker.show(Kind::Save, &["sue".to_owned()], "Untitled.sue")
        else {
            panic!("iOS saves to Sue's cache first");
        };
        assert!(picker.system.0.shown.lock().unwrap().is_empty());
        assert!(!picker.busy());
        write(&file, "project");
        picker.deliver();
        assert!(picker.poll().is_empty());
        assert_eq!(
            *picker.system.0.exported.lock().unwrap(),
            std::slice::from_ref(&file)
        );
        assert!(picker.busy(), "waiting for the export picker");
        picker
            .system
            .0
            .answer_with(Answer::Chosen("/Files/Untitled.sue".to_owned()));
        assert!(picker.poll().is_empty());
        assert!(!picker.busy());

        // A chosen folder is a path to write in directly.
        picker.show(Kind::Folder, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen("/Files/Exports".to_owned()));
        assert_eq!(chosen(&picker.poll()), PathBuf::from("/Files/Exports"));

        // An opened file is a copy that nothing writes back.
        let picked = dir.join("documents").join("Song.wav");
        fs::write(&picked, b"samples").unwrap();
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(picked.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        write(&copy, "samples, edited");
        picker.deliver();
        assert!(!picker.busy());
        let _ = fs::remove_dir_all(dir);
    }

    fn place(name: &str, folder: Option<&str>) -> Option<ShownPlace> {
        Some(ShownPlace {
            name: name.to_owned(),
            folder: folder.map(str::to_owned),
        })
    }

    #[test]
    fn staged_paths_show_what_people_chose() {
        let dir = scratch("shown");
        let documents = dir.join("documents");
        let picture = documents.join("Picture.png");
        fs::write(&picture, b"pixels").unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));

        // An opened document reads as its name in its folder.
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(picture.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        let shown = picker.shown(&copy);
        assert_eq!(shown, place("Picture.png", Some("documents")));
        assert_eq!(shown.unwrap().to_string(), "Picture.png in documents");

        // So does a new document saved somewhere.
        picker.show(Kind::Save, &[], "Novel.docx");
        let novel = documents.join("Novel (1).docx");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(novel.to_string_lossy().into_owned()));
        let file = chosen(&picker.poll());
        assert_eq!(
            picker.shown(&file),
            place("Novel (1).docx", Some("documents"))
        );

        // A chosen folder, and every file made in it, read as that folder.
        picker.show(Kind::Folder, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(documents.to_string_lossy().into_owned()));
        let staged = chosen(&settle(&mut picker));
        let outer = dir.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(picker.shown(&staged), place("documents", Some(&outer)));
        let inner = format!("{outer}/documents");
        for name in ["Picture.png", "Picture.jxl"] {
            assert_eq!(picker.shown(&staged.join(name)), place(name, Some(&inner)));
        }

        // Anything else is not a pick: its own path shows.
        assert_eq!(picker.shown(copy.parent().unwrap()), None);
        assert_eq!(picker.shown(&staged.join("sub").join("a.png")), None);
        assert_eq!(picker.shown(&picture), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn files_beside_an_opened_copy_stay_in_the_cache() {
        let dir = scratch("strands");
        let documents = dir.join("documents");
        let picture = documents.join("Picture.png");
        fs::write(&picture, b"pixels").unwrap();
        let mut picker = Picker::new(Android::default(), dir.join("cache"));

        // A document opened on its own grants only itself: a new file
        // beside its copy goes nowhere, and the engine says so.
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(picture.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        let beside = copy.with_file_name("Picture.jxl");
        assert!(!picker.strands(&copy));
        assert!(picker.strands(copy.parent().unwrap()));
        assert!(picker.strands(&beside));
        write(&beside, "converted");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert!(!documents.join("Picture.jxl").exists());

        // A chosen folder takes new files, named as they were written.
        picker.show(Kind::Folder, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(documents.to_string_lossy().into_owned()));
        let staged = chosen(&settle(&mut picker));
        let result = staged.join("Picture.jxl");
        assert!(!picker.strands(&staged));
        assert!(!picker.strands(&result));
        assert!(picker.strands(&staged.join("sub").join("a.png")));
        write(&result, "converted");
        picker.deliver();
        assert!(settle(&mut picker).is_empty());
        assert_eq!(
            fs::read(documents.join("Picture.jxl")).unwrap(),
            b"converted"
        );

        // Paths outside Sue's cache are none of its business.
        assert!(!picker.strands(&picture));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ios_copies_strand_what_is_written_beside_them() {
        let dir = scratch("ios-strands");
        let mut picker = Picker::new(Ios::default(), dir.join("cache"));
        let song = dir.join("documents").join("Song.wav");
        fs::write(&song, b"samples").unwrap();
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(song.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        assert!(picker.strands(&copy), "an opened file is only a copy there");
        assert!(picker.strands(&copy.with_file_name("Song.flac")));

        // A chosen folder is a path Sue writes in directly.
        picker.show(Kind::Folder, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen("/Files/Exports".to_owned()));
        let folder = chosen(&picker.poll());
        assert!(!picker.strands(&folder.join("Song.flac")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn ios_saves_read_as_where_they_went() {
        let dir = scratch("ios-shown");
        let mut picker = Picker::new(Ios::default(), dir.join("cache"));
        let Picking::Chosen(file) = picker.show(Kind::Save, &[], "Untitled.sue") else {
            panic!("iOS saves to Sue's cache first");
        };
        assert_eq!(picker.shown(&file), place("Untitled.sue", None));
        write(&file, "project");
        picker.deliver();
        assert!(picker.poll().is_empty());
        picker
            .system
            .0
            .answer_with(Answer::Chosen("/Files/Untitled.sue".to_owned()));
        assert!(picker.poll().is_empty());
        assert_eq!(picker.shown(&file), place("Untitled.sue", Some("Files")));

        // An opened file is only a copy there, so it is no pick.
        let song = dir.join("documents").join("Song.wav");
        fs::write(&song, b"samples").unwrap();
        picker.show(Kind::Open, &[], "");
        picker
            .system
            .0
            .answer_with(Answer::Chosen(song.to_string_lossy().into_owned()));
        let copy = chosen(&settle(&mut picker));
        assert_eq!(picker.shown(&copy), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn android_document_uris_say_their_folder() {
        let storage = "content://com.android.externalstorage.documents";
        let downloads = "content://com.android.providers.downloads.documents";
        for (uri, folder) in [
            (
                format!("{storage}/document/primary%3ADownload%2FPicture.png"),
                Some("Download"),
            ),
            (
                format!("{storage}/document/primary%3ADownload%2FComics%2FPage%201.png"),
                Some("Download/Comics"),
            ),
            (format!("{storage}/document/primary%3APicture.png"), None),
            (
                format!("{storage}/document/1A2B-3C4D%3AMusic%2FSong.flac"),
                Some("Music"),
            ),
            (
                format!("{storage}/document/home%3ANovel.docx"),
                Some("Documents"),
            ),
            // A chosen folder, and a document made in it.
            (
                format!("{storage}/tree/primary%3ADocuments%2FExports"),
                Some("Documents"),
            ),
            (format!("{storage}/tree/primary%3ADocuments"), None),
            (
                format!("{storage}/tree/primary%3ADocuments/document/primary%3ADocuments%2Fa.jxl"),
                Some("Documents"),
            ),
            (
                format!("{downloads}/document/msf%3A1000000123"),
                Some("Download"),
            ),
            (format!("{downloads}/document/31"), Some("Download")),
            (
                format!("{downloads}/document/raw%3A%2Fstorage%2Femulated%2F0%2FDownload%2Fa.png"),
                Some("Download"),
            ),
            (format!("{downloads}/tree/downloads"), None),
            (
                "content://com.android.providers.media.documents/document/image%3A1234".to_owned(),
                None,
            ),
            (
                "content://com.google.android.apps.docs.storage/document/acc%3D1%3Bdoc%3D9"
                    .to_owned(),
                None,
            ),
            ("/sdcard/Download/a.png".to_owned(), None),
        ] {
            assert_eq!(document_folder(&uri).as_deref(), folder, "{uri}");
        }
    }

    #[test]
    fn ios_places_say_their_folder() {
        let provider = "/private/var/mobile/Containers/Shared/AppGroup/1/File Provider Storage";
        assert_eq!(
            files_folder(&format!("{provider}/Downloads/a.png")).as_deref(),
            Some("Downloads")
        );
        assert_eq!(files_folder(&format!("{provider}/a.png")), None);
        let icloud = "/private/var/mobile/Library/Mobile Documents/com~apple~CloudDocs";
        assert_eq!(files_folder(&format!("{icloud}/a.png")), None);
        assert_eq!(files_folder("a.png"), None);
    }

    #[test]
    fn escapes_decode() {
        assert_eq!(
            percent_decoded("primary%3ADownload%2Fa.png"),
            "primary:Download/a.png"
        );
        assert_eq!(percent_decoded("Caf%C3%A9%20%2"), "Caf\u{e9} %2");
        assert_eq!(percent_decoded("100%zz%+1"), "100%zz%+1");
    }

    #[test]
    fn names_from_documents_stay_one_file_name() {
        assert_eq!(file_name("a/b\\c.png"), "a_b_c.png");
        assert_eq!(file_name(".."), "file");
        assert_eq!(file_name("  "), "file");
        assert_eq!(file_name("Song (1).wav"), "Song (1).wav");
    }
}
