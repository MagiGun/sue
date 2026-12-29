//! Files: crash-safe writes, directory listings, and the file calls
//! everything above the platform makes. On computers, phones and tablets
//! these are std's own; in the browser, which has no file system, they
//! reach the page's files (kept in memory and in IndexedDB).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::time::SystemTime;

pub mod image_drop;
pub mod project;

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    /// File or folder name.
    pub name: String,
    /// Full path.
    pub path: PathBuf,
    /// `true` for folders (and links to folders).
    pub is_dir: bool,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// Last modification time, if the OS reports one.
    pub modified: Option<SystemTime>,
}

/// Compatibility junctions Windows keeps in every profile for programs from
/// before Vista. They cannot be opened, so they are never listed unless hidden
/// entries are shown.
const LEGACY_JUNCTIONS: [&str; 10] = [
    "Application Data",
    "Cookies",
    "Local Settings",
    "My Documents",
    "NetHood",
    "PrintHood",
    "Recent",
    "SendTo",
    "Start Menu",
    "Templates",
];

/// `true` for entries the OS hides from people: dot files everywhere, and
/// the legacy junctions on Windows.
#[must_use]
pub fn hidden_by_os(name: &str) -> bool {
    name.starts_with('.') || (cfg!(windows) && LEGACY_JUNCTIONS.contains(&name))
}

/// Lists `dir`: folders first, then files, each sorted by name without
/// regard to case. Names starting with a dot are skipped unless
/// `show_hidden`. Entries that vanish or cannot be read while listing are
/// left out.
///
/// # Errors
/// If `dir` itself cannot be read.
pub fn list_dir(dir: &Path, show_hidden: bool) -> io::Result<Vec<DirEntryInfo>> {
    let mut entries = listing(dir, show_hidden)?;
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

#[cfg(target_arch = "wasm32")]
fn listing(dir: &Path, show_hidden: bool) -> io::Result<Vec<DirEntryInfo>> {
    use crate::vfs::Kind;
    Ok(crate::web::store::with(|vfs| vfs.list(dir))?
        .into_iter()
        .filter(|entry| show_hidden || !hidden_by_os(&entry.name))
        .map(|entry| DirEntryInfo {
            name: entry.name,
            path: entry.path,
            is_dir: entry.kind == Kind::Folder,
            size: match entry.kind {
                Kind::File { len } => len,
                Kind::Folder => 0,
            },
            modified: entry.modified,
        })
        .collect())
}

#[cfg(not(target_arch = "wasm32"))]
fn listing(dir: &Path, show_hidden: bool) -> io::Result<Vec<DirEntryInfo>> {
    Ok(fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && hidden_by_os(&name) {
                return None;
            }
            let path = entry.path();
            // `metadata` follows links, so a link to a folder lists as one.
            let metadata = fs::metadata(&path).ok()?;
            Some(DirEntryInfo {
                name,
                path,
                is_dir: metadata.is_dir(),
                size: if metadata.is_dir() { 0 } else { metadata.len() },
                modified: metadata.modified().ok(),
            })
        })
        .collect())
}

/// Writes `bytes` to `path` atomically: a temporary file in the same directory
/// is written, flushed to disk and renamed over `path`. A crash leaves either
/// the old file or the new one, never a torn one. Parent directories are
/// created as needed.
///
/// # Errors
/// Any I/O error, or [`io::ErrorKind::InvalidInput`] if `path` has no file name.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |out| out.write_all(bytes))
}

/// Writes a **new** file, never replacing one that another writer may
/// have created since the name was chosen. Makes parent folders as needed.
/// On disk the new name is visible while the bytes are being written.
/// If a write fails, the incomplete copy is removed when possible.
///
/// # Errors
/// [`io::ErrorKind::AlreadyExists`] when the name is taken, or any I/O error.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        // The page's own file store runs synchronously on one thread.
        if exists(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        write(path, bytes)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        write_new_with(path, |out| out.write_all(bytes))
    }
}

/// Streams the contents of a new file. A competing writer that already
/// owns the destination always keeps it. Failed writes remove the partial
/// file when possible. The web file store needs one complete buffer.
///
/// # Errors
/// Returns the error from `fill`, any I/O error, or
/// [`io::ErrorKind::AlreadyExists`] for an existing path.
pub fn write_new_with(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    // A recovery point copied to a new Android project needs the same
    // provider confirmation as Save, while retaining exclusive creation.
    #[cfg(target_os = "android")]
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sue"))
        && provider_project(path)
    {
        return crate::picks::project::save_new(crate::picks::native_state(), path, fill);
    }
    write_new_then(path, fill, |_| Ok(()))
}

pub(crate) fn write_new_then(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    deliver: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        if exists(path) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let mut bytes = Vec::new();
        fill(&mut bytes)?;
        return write_new(path, &bytes);
    }
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(dir)?;
    }
    // Only a successful exclusive create can ever reach the cleanup. The
    // file closes with this block, before it is delivered.
    let result = {
        let mut file = fs::File::create_new(path)?;
        fill(&mut file).and_then(|()| file.sync_all())
    };
    let result = result.and_then(|()| deliver(path));
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

/// Writes a file to `path` atomically, as [`write_atomic`] does, its bytes
/// streamed by `fill` into the temporary file, so a large file needs no
/// second copy in memory. When `fill` fails, the old file stays as it was
/// and the temporary file is removed.
///
/// # Errors
/// What `fill` returns, any I/O error, or [`io::ErrorKind::InvalidInput`]
/// if `path` has no file name.
pub fn write_atomic_with(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    write_atomic_then(path, fill, |_| Ok(()))
}

/// Saves a project on its worker. A picked Android document must accept
/// the entire stream before the local copy or the save cursor advances.
///
/// # Errors
/// Any error from the writer, local file system or document provider.
pub fn write_project_with(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    #[cfg(target_os = "android")]
    {
        crate::picks::project::save(crate::picks::native_state(), path, fill)
    }
    #[cfg(not(target_os = "android"))]
    write_atomic_with(path, fill)
}

/// Whether this project path may have a separate document provider.
#[must_use]
pub fn provider_project(path: &Path) -> bool {
    #[cfg(target_os = "android")]
    {
        crate::picks::native().stages(path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        false
    }
}

/// Refreshes a project opened from Recents after a restart. A deferred
/// answer comes back just like a file pick. Local files need no refresh.
pub fn refresh_project(path: &Path) -> Option<crate::Picking> {
    #[cfg(target_os = "android")]
    {
        crate::picks::native().refresh_project(path)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = path;
        None
    }
}

/// Run a fallible delivery on the complete, flushed file before committing
/// it locally. Never expose an unconfirmed project as a recent save.
pub(crate) fn write_atomic_then(
    path: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    deliver: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    stage_seekable(path, |out| fill(out), deliver, false)
}

/// A temporary output that can be revisited to fill container headers.
pub trait SeekWriter: Write + io::Seek {}

impl<W: Write + io::Seek> SeekWriter for W {}

/// Stream a seekable file, replacing the destination after all writes succeed.
///
/// # Errors
/// Fails on a callback, flush or replacement error.
pub fn write_atomic_seekable(
    path: &Path,
    fill: impl FnOnce(&mut dyn SeekWriter) -> io::Result<()>,
) -> io::Result<()> {
    stage_seekable(path, fill, |_| Ok(()), false)
}

fn stage_seekable(
    path: &Path,
    fill: impl FnOnce(&mut dyn SeekWriter) -> io::Result<()>,
    deliver: impl FnOnce(&Path) -> io::Result<()>,
    only_new: bool,
) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        let mut bytes = io::Cursor::new(Vec::new());
        fill(&mut bytes)?;
        return if only_new {
            write_new(path, &bytes.into_inner())
        } else {
            write(path, bytes.into_inner())
        };
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    // Concurrent exports in the same process need separate staging
    // files. Never truncate or clean up a name owned by another writer.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let (temporary, file) = loop {
        let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = path.with_file_name(format!(
            ".{}.{}.{next}.tmp",
            file_name.to_string_lossy(),
            std::process::id()
        ));
        match fs::File::create_new(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        let mut out = io::BufWriter::new(file);
        fill(&mut out)?;
        // The file closes with this statement, before it is delivered.
        out.into_inner()
            .map_err(io::IntoInnerError::into_error)?
            .sync_all()?;
        deliver(&temporary)?;
        if only_new {
            publish_new(&temporary, path)?;
            let _ = fs::remove_file(&temporary);
            Ok(())
        } else {
            fs::rename(&temporary, path)
        }
    })();
    if result.is_err() {
        // Best effort: the temporary file is garbage either way.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// A file opened for reading, that can seek: a few small reads take one
/// part of a large file without reading the rest. In the browser the
/// whole file is read at once.
#[derive(Debug)]
pub struct FileReader(Reader);

#[derive(Debug)]
enum Reader {
    #[cfg(not(target_arch = "wasm32"))]
    File(io::BufReader<fs::File>),
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    Memory(io::Cursor<Vec<u8>>),
}

impl io::Read for FileReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match &mut self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Reader::File(file) => file.read(buffer),
            Reader::Memory(bytes) => bytes.read(buffer),
        }
    }
}

impl io::Seek for FileReader {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        match &mut self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Reader::File(file) => file.seek(to),
            Reader::Memory(bytes) => bytes.seek(to),
        }
    }
}

/// Resolve a file explicitly named by a local project. Only plain
/// sibling files are eligible. A shortcut or link cannot point the
/// reader at a different project directory.
///
/// # Errors
/// Returns an error for a missing file or directory, a path component,
/// an alternate stream, a symlink or a file outside the given folder.
pub fn local_sibling(project: &Path, name: &str) -> io::Result<std::path::PathBuf> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    if Path::new(name).file_name() != Some(std::ffi::OsStr::new(name))
        || name.contains(['/', '\\', ':', '\0'])
    {
        return Err(invalid());
    }
    let dir = project
        .parent()
        .filter(|v| !v.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let file = dir.join(name);
    #[cfg(not(target_arch = "wasm32"))]
    {
        if !fs::symlink_metadata(&file)?.file_type().is_file()
            || file.canonicalize()?.parent() != Some(dir.canonicalize()?.as_path())
        {
            return Err(invalid());
        }
    }
    if !metadata(&file)?.is_file() {
        return Err(invalid());
    }
    Ok(file)
}

/// Opens the file at `path` for reading.
///
/// # Errors
/// If it is missing or cannot be opened.
pub fn open(path: impl AsRef<Path>) -> io::Result<FileReader> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        read(path).map(|bytes| FileReader(Reader::Memory(io::Cursor::new(bytes))))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::File::open(path).map(|file| FileReader(Reader::File(io::BufReader::new(file))))
    }
}

/// Adds `bytes` to the end of the file at `path` (made if missing) and
/// waits until they are on disk. A crash may leave part of them; readers
/// of an appended file check what they read (the autosave journal does).
///
/// # Errors
/// Any I/O error.
pub fn append(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let (path, bytes) = (path.as_ref(), bytes.as_ref());
    #[cfg(target_arch = "wasm32")]
    {
        let mut whole = read(path).unwrap_or_default();
        whole.extend_from_slice(bytes);
        write(path, whole)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_data()
    }
}

/// What [`metadata`] says about a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    is_dir: bool,
    len: u64,
    modified: Option<SystemTime>,
}

impl Metadata {
    /// `true` for a folder.
    #[must_use]
    pub fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// `true` for a file.
    #[must_use]
    pub fn is_file(&self) -> bool {
        !self.is_dir
    }

    /// The size in bytes (0 for a folder).
    #[must_use]
    pub fn len(&self) -> u64 {
        self.len
    }

    /// `true` for an empty file or a folder.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// When the file was last written, if known.
    #[must_use]
    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }
}

/// What is at `path`, following links.
///
/// # Errors
/// If nothing is there or it cannot be read.
pub fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        use crate::vfs::Kind;
        crate::web::store::with(|vfs| {
            let modified = vfs.get(path).map(|file| file.modified);
            match vfs.kind(path) {
                Some(Kind::File { len }) => Ok(Metadata {
                    is_dir: false,
                    len,
                    modified,
                }),
                Some(Kind::Folder) => Ok(Metadata {
                    is_dir: true,
                    len: 0,
                    modified: None,
                }),
                None => Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{} does not exist", path.display()),
                )),
            }
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let metadata = fs::metadata(path)?;
        Ok(Metadata {
            is_dir: metadata.is_dir(),
            len: if metadata.is_dir() { 0 } else { metadata.len() },
            modified: metadata.modified().ok(),
        })
    }
}

/// `true` if anything is at `path`.
#[must_use]
pub fn exists(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok()
}

/// `true` if a file is at `path`.
#[must_use]
pub fn is_file(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// `true` if a folder is at `path`.
#[must_use]
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// The bytes of the file at `path`.
///
/// # Errors
/// If it is missing, a folder, or cannot be read.
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::with(|vfs| vfs.read(path))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::read(path)
    }
}

/// The text of the UTF-8 file at `path`.
///
/// # Errors
/// As [`read`], and [`io::ErrorKind::InvalidData`] for text that is not
/// UTF-8.
pub fn read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read(path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Writes `bytes` to the file at `path`, replacing it. On disk the
/// folder must exist; in the browser it is made.
///
/// # Errors
/// Any I/O error.
pub fn write(path: impl AsRef<Path>, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let (path, bytes) = (path.as_ref(), bytes.as_ref());
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::write(path, bytes)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::write(path, bytes)
    }
}

/// Makes the folder `path` and every folder above it.
///
/// # Errors
/// Any I/O error.
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::with(|vfs| vfs.create_dir_all(path));
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::create_dir_all(path)
    }
}

/// Removes the file at `path`.
///
/// # Errors
/// If it is missing or cannot be removed.
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::remove_file(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::remove_file(path)
    }
}

/// Removes the folder `path` and everything in it.
///
/// # Errors
/// If it is missing or cannot be removed.
pub fn remove_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = path.as_ref();
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::remove_dir_all(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::remove_dir_all(path)
    }
}

/// Remove a directory only while it is empty. Never recursively
/// delete a directory created by a job during cancellation.
///
/// # Errors
/// If the directory is not empty, missing, or cannot be removed.
pub fn remove_empty_dir(path: &Path) -> io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        if !crate::list_dir(path, true)?.is_empty() {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        crate::web::store::remove_dir_all(path)
    }
    #[cfg(not(target_arch = "wasm32"))]
    fs::remove_dir(path)
}

/// Publish a complete local staging file under a new name beside it.
/// A link exposes the complete file without allocating a second copy.
/// On volumes without links, stream one file to an exclusive handle.
/// The caller should unlink the staging name after each success.
///
/// # Errors
/// If the name is taken or the staged file cannot be published.
pub fn publish_new(staged: &Path, target: &Path) -> io::Result<()> {
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    match fs::hard_link(staged, target) {
        Ok(()) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(error),
        Err(_) => {}
    }
    write_new_with(target, |out| {
        io::copy(&mut open(staged)?, out)?;
        Ok(())
    })
}

/// Moves the file at `from` to `to`, replacing it.
///
/// # Errors
/// If `from` is missing or the move fails.
pub fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
    let (from, to) = (from.as_ref(), to.as_ref());
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::store::rename(from, to)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        fs::rename(from, to)
    }
}

/// `true` when `error` says another program holds the file open (a
/// sharing or lock violation on Windows, a busy file elsewhere), so the
/// person can close it there and try again.
#[must_use]
pub fn in_use(error: &io::Error) -> bool {
    if error.kind() == io::ErrorKind::ResourceBusy {
        return true;
    }
    let Some(code) = error.raw_os_error() else {
        return false;
    };
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION,
        // ERROR_USER_MAPPED_FILE.
        matches!(code, 32 | 33 | 1224)
    }
    #[cfg(unix)]
    {
        // EBUSY, ETXTBSY.
        matches!(code, 16 | 26)
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = code;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_another_program_holds_is_in_use() {
        assert!(in_use(&io::Error::from(io::ErrorKind::ResourceBusy)));
        assert!(!in_use(&io::Error::from(io::ErrorKind::NotFound)));
        #[cfg(windows)]
        assert!(in_use(&io::Error::from_raw_os_error(32)));
        #[cfg(unix)]
        assert!(in_use(&io::Error::from_raw_os_error(16)));
    }

    #[test]
    fn the_portable_calls_reach_the_files() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-io-test-{}-{unique}", std::process::id()));
        let file = dir.join("deep").join("a.txt");
        create_dir_all(file.parent().unwrap()).unwrap();
        write(&file, b"words").unwrap();
        assert!(exists(&file) && is_file(&file) && is_dir(&dir));
        assert_eq!(metadata(&file).unwrap().len(), 5);
        assert!(metadata(&dir).unwrap().is_dir());
        assert_eq!(read_to_string(&file).unwrap(), "words");
        let moved = dir.join("b.txt");
        rename(&file, &moved).unwrap();
        assert_eq!(read(&moved).unwrap(), b"words");
        remove_file(&moved).unwrap();
        assert!(!exists(&moved));
        remove_dir_all(&dir).unwrap();
        assert!(metadata(&dir).is_err());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn a_new_copy_never_replaces_a_file_and_cleans_up_a_failed_write() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-fs-copy-{}-{unique}", std::process::id()));
        let path = dir.join("copy.clip");
        write_new(&path, b"original").unwrap();
        let error = write_new(&path, b"other").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(read(&path).unwrap(), b"original");
        let staged = dir.join("frame.part");
        write_new(&staged, b"frame").unwrap();
        assert!(remove_empty_dir(&dir).is_err());
        assert!(publish_new(&staged, &path).is_err());
        assert_eq!(read(&path).unwrap(), b"original");
        let ready = dir.join("frame.png");
        publish_new(&staged, &ready).unwrap();
        remove_file(staged).unwrap();
        assert_eq!(read(&ready).unwrap(), b"frame");
        remove_file(ready).unwrap();
        let failed = dir.join("failed.clip");
        let result = write_new_with(&failed, |out| {
            out.write_all(b"partial")?;
            Err(io::Error::other("out of space"))
        });
        assert!(result.is_err());
        assert!(!exists(&failed));
        remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn simultaneous_streams_to_one_target_cannot_mix_or_delete_each_other() {
        let dir = std::env::temp_dir().join(format!("sue-overlap-{}", std::process::id()));
        let file = dir.join("book.pdf");
        // Keep the outer stream open while the second one completes.
        // Either final writer may win, but only with its own whole file.
        let failure = write_atomic_with(&file, |out| {
            out.write_all(b"unfinished")?;
            write_atomic(&file, b"inner")?;
            out.write_all(b" abandoned")?;
            Err(io::Error::other("cancelled"))
        });
        assert!(failure.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"inner");
        write_atomic_with(&file, |out| {
            out.write_all(b"one ")?;
            write_atomic(&file, b"another")?;
            out.write_all(b"complete document")
        })
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"one complete document");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_file(&file).unwrap();
        fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn writes_replace_files_atomically() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-fs-test-{}-{unique}", std::process::id()));
        let file = dir.join("nested").join("default.suerice");
        write_atomic(&file, b"gap = 8\n").unwrap();
        write_atomic(&file, b"gap = 12\n").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"gap = 12\n");
        let entries = fs::read_dir(file.parent().unwrap()).unwrap().count();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(entries, 1, "no temporary files are left behind");
        assert!(write_atomic(Path::new(""), b"").is_err());
    }

    #[test]
    fn a_failed_streamed_write_leaves_the_old_file_and_appends_add() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-fs-with-{}-{unique}", std::process::id()));
        let file = dir.join("work.sue");
        write_atomic_with(&file, |out| out.write_all(b"old")).unwrap();
        let failed = write_atomic_with(&file, |out| {
            out.write_all(b"half")?;
            Err(io::Error::other("the disk is full"))
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "no temporary file");
        let failed = write_atomic_seekable(&file, |out| {
            out.write_all(b"0000payload")?;
            out.rewind()?;
            out.write_all(b"0007")?;
            Err(io::Error::other("encoder stopped while indexing"))
        });
        assert!(failed.is_err());
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        write_atomic_seekable(&file, |out| {
            out.write_all(b"0000payload")?;
            out.rewind()?;
            out.write_all(b"0007")
        })
        .unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"0007payload");
        let journal = dir.join("work.journal");
        append(&journal, b"ab").unwrap();
        append(&journal, b"cd").unwrap();
        assert_eq!(fs::read(&journal).unwrap(), b"abcd");
        let mut reader = open(&journal).unwrap();
        io::Seek::seek(&mut reader, io::SeekFrom::Start(2)).unwrap();
        let mut rest = String::new();
        io::Read::read_to_string(&mut reader, &mut rest).unwrap();
        assert_eq!(rest, "cd");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listings_put_folders_first_and_hide_dotfiles() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-ls-test-{}-{unique}", std::process::id()));
        fs::create_dir_all(dir.join("Zeta")).unwrap();
        fs::create_dir_all(dir.join("alpha")).unwrap();
        fs::write(dir.join("b.txt"), b"hello").unwrap();
        fs::write(dir.join("A.jxl"), b"x").unwrap();
        fs::write(dir.join(".hidden"), b"").unwrap();
        let names = |show_hidden| -> Vec<String> {
            list_dir(&dir, show_hidden)
                .unwrap()
                .into_iter()
                .map(|entry| entry.name)
                .collect()
        };
        assert_eq!(names(false), ["alpha", "Zeta", "A.jxl", "b.txt"]);
        assert_eq!(names(true).len(), 5);
        let listing = list_dir(&dir, false).unwrap();
        assert!(listing[0].is_dir && listing[0].size == 0);
        assert_eq!(listing[3].size, 5);
        fs::remove_dir_all(&dir).unwrap();
        assert!(list_dir(&dir, false).is_err());
    }
}
