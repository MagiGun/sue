//! A copy of what a person made, in a folder of theirs: their projects,
//! the work not saved yet, and what the studios keep for them (brushes,
//! materials, color sets). The updater offers it before a new version
//! goes in, because a new version need not read the files of an old one
//! (backbone rule 4).
//!
//! What goes in comes from two hooks of a studio:
//! [`crate::SueApplet::keepsakes`] hands over the things it keeps, each a
//! file or a folder in a group people read, and
//! [`crate::SueApplet::open_copies`] writes a project as files that every
//! version, and other programs, open. [`Parcel::save`] writes it all on a
//! job, so the interface never waits.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use sue_core::{JobContext, SueFile};
use sue_platform::fs;

use crate::work::{Autosave, title_of};

/// The files a [`Maker`] made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Made {
    /// Their bytes: usually one file, more when all of it is too large
    /// for one.
    pub files: Vec<Vec<u8>>,
    /// What could not go into them, each with why.
    pub left: Vec<String>,
}

/// Makes a keepsake's files on the job, so a large library never holds
/// the window up.
pub type Maker = Box<dyn FnOnce(&JobContext) -> Made + Send>;

/// Where the contents of one [`Keepsake`] are.
pub enum KeepsakeSource {
    /// Files made on the job.
    Make(Maker),
    /// A file, already made.
    Bytes(Vec<u8>),
    /// A file to copy.
    File(PathBuf),
    /// A folder to copy with everything in it.
    Folder(PathBuf),
}

/// Something a studio keeps for a person, on its way to their folder.
pub struct Keepsake {
    /// The folder it goes into, as people read it, e.g. `Brushes`.
    pub group: String,
    /// How it comes back into Sue, for the note in the folder.
    pub back: String,
    /// Its file or folder name there.
    pub name: String,
    /// How many things a person made are in it. 0 for what is only good
    /// to have (settings): on its own that is no reason to ask.
    pub count: usize,
    /// What it holds.
    pub source: KeepsakeSource,
}

impl std::fmt::Debug for Keepsake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Keepsake")
            .field("group", &self.group)
            .field("name", &self.name)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

/// Takes one file of a project's open copy: its name and its bytes.
pub type PutCopy<'a> = dyn FnMut(&str, &[u8]) -> Result<(), String> + 'a;

/// Writes the project in a [`SueFile`], with its title, as files every
/// version and other programs open, one for each picture. Runs on a job.
pub type OpenCopies = fn(&SueFile, &str, &JobContext, &mut PutCopy<'_>) -> Result<(), String>;

/// Where a project comes from.
pub enum WorkSource {
    /// A file on this computer.
    File(PathBuf),
    /// Work Sue kept by itself.
    Kept(Autosave),
    /// The work open now, made into a file on the job.
    Open(Box<dyn FnOnce(&JobContext) -> SueFile + Send>),
}

/// A project to copy.
pub struct Work {
    /// Its name, as people read it.
    pub name: String,
    /// Nobody saved it yet.
    pub unsaved: bool,
    /// Where it comes from.
    pub source: WorkSource,
}

impl std::fmt::Debug for Work {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Work")
            .field("name", &self.name)
            .field("unsaved", &self.unsaved)
            .finish_non_exhaustive()
    }
}

/// Everything that goes into the folder.
#[derive(Debug, Default)]
pub struct Parcel {
    /// The projects.
    pub work: Vec<Work>,
    /// What the studios keep.
    pub keepsakes: Vec<Keepsake>,
    /// How the studios write a project as open files.
    pub copies: Vec<OpenCopies>,
}

/// How saving went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    /// The folder everything went into.
    pub folder: PathBuf,
    /// How many files were written.
    pub files: usize,
    /// What could not be saved, each with why.
    pub left: Vec<String>,
}

impl Parcel {
    /// The groups with things people made and how many each holds, in the
    /// order they are written.
    #[must_use]
    pub fn groups(&self) -> Vec<(String, usize)> {
        let mut groups: Vec<(String, usize)> = Vec::new();
        let mut add = |group: String, count: usize| {
            if count == 0 {
                return;
            }
            match groups.iter_mut().find(|(known, _)| *known == group) {
                Some((_, sum)) => *sum += count,
                None => groups.push((group, count)),
            }
        };
        for work in &self.work {
            add(group_of(work), 1);
        }
        for keepsake in &self.keepsakes {
            add(keepsake.group.clone(), keepsake.count);
        }
        groups
    }

    /// Writes everything into a new folder in `parent`, named `name` (or
    /// `name (2)` when there is one already). One thing that cannot be
    /// written does not stop the others: [`Saved::left`] names it, and so
    /// does the note in the folder. Runs on any thread.
    ///
    /// # Errors
    /// If the folder cannot be made or the job is cancelled; the new
    /// folder is then removed again.
    pub fn save(self, parent: &Path, name: &str, job: &JobContext) -> Result<Saved, String> {
        // The folders to copy are listed first, so a copy put inside one
        // of them never copies itself.
        let mut steps = Vec::new();
        for keepsake in self.keepsakes {
            let mut files = Vec::new();
            if let KeepsakeSource::Folder(from) = &keepsake.source {
                list(from, Path::new(""), &mut files);
            }
            steps.push((keepsake, files));
        }
        let mut backs: Vec<(String, String)> = Vec::new();
        let groups = self
            .work
            .iter()
            .map(|work| (group_of(work), tr!("keep-projects-back")))
            .chain(
                steps
                    .iter()
                    .map(|(keepsake, _)| (keepsake.group.clone(), keepsake.back.clone())),
            );
        for (group, back) in groups {
            if !backs.iter().any(|(known, _)| *known == group) {
                backs.push((group, back));
            }
        }
        let folder = new_folder(parent, name).map_err(|error| error.to_string())?;
        let mut packer = Packer {
            folder: folder.clone(),
            taken: BTreeSet::new(),
            files: 0,
            left: Vec::new(),
        };
        let total = (self.work.len() + steps.len()).max(1) as f32;
        let mut done = 0.0;
        for work in self.work {
            if job.is_cancelled() {
                break;
            }
            packer.work(work, &self.copies, job);
            done += 1.0;
            job.set_progress(done / total);
        }
        for (keepsake, files) in steps {
            if job.is_cancelled() {
                break;
            }
            packer.keepsake(keepsake, &files, job);
            done += 1.0;
            job.set_progress(done / total);
        }
        if job.is_cancelled() {
            let _ = fs::remove_dir_all(&folder);
            return Err(tr!("keep-stopped"));
        }
        let note = about(&backs, &packer.left);
        if let Err(error) = fs::write(folder.join(tr!("keep-about-file")), note.as_bytes()) {
            packer.left.push(left(&tr!("keep-about-file"), &error));
        }
        job.set_progress(1.0);
        Ok(Saved {
            folder,
            files: packer.files,
            left: packer.left,
        })
    }
}

fn group_of(work: &Work) -> String {
    if work.unsaved {
        tr!("keep-unsaved")
    } else {
        tr!("keep-projects")
    }
}

/// What the folder is and how each group comes back, for its note.
fn about(backs: &[(String, String)], left: &[String]) -> String {
    let mut text = tr!("keep-about");
    for (group, back) in backs {
        text.push_str(&format!("\n\n{group}\n{back}"));
    }
    if !left.is_empty() {
        text.push_str("\n\n");
        text.push_str(&tr!("keep-about-left"));
        for line in left {
            text.push_str("\n- ");
            text.push_str(line);
        }
    }
    text.push('\n');
    // Notepad and the programs beside it read both, people expect this.
    text.replace('\n', "\r\n")
}

fn left(name: &str, error: &impl std::fmt::Display) -> String {
    tr!("keep-left", name = name, error = error.to_string())
}

/// Every file under `dir`, by its path from there.
fn list(dir: &Path, below: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::list_dir(&dir.join(below), true).unwrap_or_default() {
        let path = below.join(&entry.name);
        if entry.is_dir {
            list(dir, &path, files);
        } else {
            files.push(path);
        }
    }
}

/// Makes the folder `name` in `parent`, numbered when there is one.
fn new_folder(parent: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(parent)?;
    let folder = (1_u32..)
        .map(|number| {
            parent.join(if number == 1 {
                name.to_owned()
            } else {
                format!("{name} ({number})")
            })
        })
        .find(|path| !fs::exists(path))
        .unwrap_or_else(|| parent.join(name));
    fs::create_dir_all(&folder)?;
    Ok(folder)
}

/// `name` as a file name every system takes: no separators or reserved
/// signs, no reserved device names, no dots or spaces at its end, and not
/// too long. `Untitled` when nothing is left.
#[must_use]
pub fn file_name(name: &str) -> String {
    let mut clean: String = name
        .trim()
        .chars()
        .map(|sign| {
            if sign.is_control() || r#"\/:*?"<>|"#.contains(sign) {
                '_'
            } else {
                sign
            }
        })
        .collect();
    clean.truncate(clean.floor_char_boundary(120));
    let clean = clean.trim_end_matches(['.', ' ']).trim_start();
    if clean.is_empty() {
        return tr!("untitled");
    }
    let stem = clean.split('.').next().unwrap_or(clean).trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|word| stem.eq_ignore_ascii_case(word))
        || (stem.len() == 4
            && stem.is_ascii()
            && ["COM", "LPT"]
                .iter()
                .any(|word| stem[..3].eq_ignore_ascii_case(word))
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        format!("_{clean}")
    } else {
        clean.to_owned()
    }
}

/// Writes things into the folder one by one, each under a name of its own.
struct Packer {
    folder: PathBuf,
    /// The paths written, in lowercase: Windows and macOS keep one file
    /// for `Ink` and `ink`.
    taken: BTreeSet<String>,
    files: usize,
    left: Vec<String>,
}

impl Packer {
    /// A path in the folder's `group` nothing has yet: `stem` with
    /// `extension` (empty for a folder), numbered when it is taken.
    fn path(&mut self, group: &str, stem: &str, extension: &str) -> PathBuf {
        let group = file_name(group);
        let stem = file_name(stem);
        let end = if extension.is_empty() {
            String::new()
        } else {
            format!(".{extension}")
        };
        let mut number = 1_u32;
        loop {
            let name = if number == 1 {
                format!("{stem}{end}")
            } else {
                format!("{stem} ({number}){end}")
            };
            if self.taken.insert(format!("{group}/{name}").to_lowercase()) {
                return self.folder.join(&group).join(name);
            }
            number += 1;
        }
    }

    fn write(&mut self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
        self.files += 1;
        Ok(())
    }

    fn work(&mut self, work: Work, copies: &[OpenCopies], job: &JobContext) {
        let group = group_of(&work);
        let loaded = match work.source {
            WorkSource::File(path) => fs::read(&path)
                .map_err(|error| error.to_string())
                .map(|bytes| (SueFile::from_bytes(&bytes), bytes)),
            WorkSource::Kept(kept) => kept.load().map(|file| {
                let bytes = file.to_bytes();
                (Ok(file), bytes)
            }),
            WorkSource::Open(make) => {
                let file = make(job);
                let bytes = file.to_bytes();
                Ok((Ok(file), bytes))
            }
        };
        let (file, bytes) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => return self.left.push(left(&work.name, &error)),
        };
        let path = self.path(&group, &work.name, "sue");
        let title = title_of(&path);
        if let Err(error) = self.write(&path, &bytes) {
            self.left.push(left(&title, &error));
        }
        drop(bytes);
        // The copies other programs open sit beside it. A file no studio
        // reads still went in as it is.
        let Ok(file) = file else {
            return;
        };
        for copy in copies {
            if job.is_cancelled() {
                return;
            }
            let result = copy(&file, &title, job, &mut |name, bytes| {
                let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
                let path = self.path(&group, stem, extension);
                self.write(&path, bytes).map_err(|error| error.to_string())
            });
            if let Err(error) = result {
                self.left.push(left(&title, &error));
            }
        }
    }

    fn keepsake(&mut self, keepsake: Keepsake, files: &[PathBuf], job: &JobContext) {
        let name = file_name(&keepsake.name);
        let split = Path::new(&name);
        let extension = match keepsake.source {
            KeepsakeSource::Folder(_) => String::new(),
            _ => split
                .extension()
                .map(|extension| extension.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let stem = if extension.is_empty() {
            name.clone()
        } else {
            title_of(split)
        };
        let source = match keepsake.source {
            KeepsakeSource::Make(make) => {
                let made = make(job);
                self.left.extend(made.left);
                for bytes in made.files {
                    let path = self.path(&keepsake.group, &stem, &extension);
                    if let Err(error) = self.write(&path, &bytes) {
                        self.left.push(left(&name, &error));
                    }
                }
                return;
            }
            source => source,
        };
        let path = self.path(&keepsake.group, &stem, &extension);
        let result = match source {
            KeepsakeSource::Make(_) => Ok(()),
            KeepsakeSource::Bytes(bytes) => self.write(&path, &bytes),
            KeepsakeSource::File(from) => {
                fs::read(from).and_then(|bytes| self.write(&path, &bytes))
            }
            KeepsakeSource::Folder(from) => {
                let mut result = Ok(());
                for file in files {
                    let copied = fs::read(from.join(file))
                        .and_then(|bytes| self.write(&path.join(file), &bytes));
                    if let Err(error) = copied {
                        result = Err(io::Error::new(
                            error.kind(),
                            format!("{}: {error}", file.display()),
                        ));
                    }
                }
                result
            }
        };
        if let Err(error) = result {
            self.left.push(left(&name, &error));
        }
    }
}

#[cfg(test)]
mod tests;
