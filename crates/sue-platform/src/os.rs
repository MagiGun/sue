//! Hand-offs to the operating system: the default web browser, the file
//! manager, the system's own open, save and folder dialogs, and the
//! clipboard.

use std::io;
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "windows", test))]
mod clipboard;

// Copy publishes on a worker. Until it finishes, an immediate paste
// should use the new in-app copy instead of the previous OS bitmap.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
static COPYING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The name the person signed in to this computer with, where the system
/// tells programs (not on phones, not in a browser).
#[must_use]
pub fn user_name() -> Option<String> {
    ["USERNAME", "USER", "LOGNAME"]
        .iter()
        .find_map(|key| named(std::env::var(key).ok()?))
}

/// What this computer is called on its network, where the system tells
/// programs (not on phones, not in a browser). Asked for once.
#[must_use]
pub fn computer_name() -> Option<String> {
    static NAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    NAME.get_or_init(|| {
        let set = || named(std::env::var("COMPUTERNAME").ok()?);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let asked = || {
            let kept = std::fs::read_to_string("/etc/hostname").ok();
            kept.and_then(named).or_else(|| {
                let said = std::process::Command::new("hostname").output().ok()?;
                named(String::from_utf8(said.stdout).ok()?)
            })
        };
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let asked = || None;
        set().or_else(asked)
    })
    .clone()
}

/// `name` on one line without the network's own ending; nothing if that
/// leaves nothing.
fn named(name: String) -> Option<String> {
    let name = name.lines().next()?.trim();
    let name = name.strip_suffix(".local").unwrap_or(name);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Puts `text` on the system clipboard (`arboard`). Text fields copy and
/// paste through egui on their own; this is for buttons such as "Copy path".
///
/// # Errors
/// The clipboard's message when it is unavailable.
pub fn copy_text(text: &str) -> Result<(), String> {
    if crate::is_agent_session() {
        return Err("the system clipboard is disabled in agent sessions".to_owned());
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::page::copy_text(text)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.set_text(text.to_owned()))
            .map_err(|error| error.to_string())
    }
    #[cfg(target_os = "android")]
    {
        crate::android::copy_text(text)
    }
    #[cfg(target_os = "ios")]
    {
        let _ = text;
        Err("there is no system clipboard to reach here; select the text and copy it".to_owned())
    }
}

/// Puts a picture (`width` by `height` pixels of RGBA, 8 bits each,
/// alpha not premultiplied) on the system clipboard, for another program
/// to paste: a web page, a chat, another editor. The work is done on a
/// thread of its own, so a big picture never holds up a frame; a
/// clipboard that cannot be reached loses nothing but that.
pub fn copy_image(width: u32, height: u32, rgba: Vec<u8>) {
    if crate::is_agent_session() {
        return;
    }
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    {
        let (columns, rows) = (width as usize, height as usize);
        let needed = columns
            .checked_mul(rows)
            .and_then(|pixels| pixels.checked_mul(4));
        if columns == 0 || rows == 0 || needed != Some(rgba.len()) {
            return;
        }
        struct Publishing;
        impl Drop for Publishing {
            fn drop(&mut self) {
                COPYING.fetch_sub(1, std::sync::atomic::Ordering::Release);
            }
        }
        COPYING.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let publishing = Publishing;
        let job = move || {
            let _publishing = publishing;
            let picture = arboard::ImageData {
                width: columns,
                height: rows,
                bytes: rgba.into(),
            };
            if let Ok(mut board) = arboard::Clipboard::new()
                && board.set_image(picture).is_ok()
            {
                keep_serving(board);
            }
        };
        // Should the thread fail to start, this one copy is all that is lost.
        let _ = std::thread::Builder::new()
            .name("sue-copy-image".into())
            .spawn(job);
    }
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
    drop((width, height, rgba));
}

/// Keeps a clipboard that was just written to, for as long as it matters.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn keep_serving(board: arboard::Clipboard) {
    // X11 and Wayland have no clipboard store: the program that copied
    // answers every paste itself, so the handle lives on here until the
    // next copy takes its place.
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        use std::sync::{Mutex, PoisonError};
        static SERVING: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);
        let mut serving = SERVING.lock().unwrap_or_else(PoisonError::into_inner);
        *serving = Some(board);
    }
    // Windows and macOS take the copied data over at once.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    drop(board);
}

/// The text on the system clipboard, if there is any: for a Paste button
/// (keyboard shortcuts paste through egui on their own). `None` in the
/// browser, which hands the clipboard over only in its own paste event.
#[must_use]
pub fn paste_text() -> Option<String> {
    if crate::is_agent_session() {
        return None;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        arboard::Clipboard::new()
            .and_then(|mut clipboard| clipboard.get_text())
            .ok()
    }
    #[cfg(target_os = "android")]
    {
        crate::android::paste_text()
    }
    #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
    {
        None
    }
}

/// True on desktop systems where Paste can read a bitmap directly.
/// Browser paste events already deliver images as staged file drops.
pub const HAS_IMAGE_CLIPBOARD: bool = cfg!(not(any(
    target_os = "android",
    target_os = "ios",
    target_arch = "wasm32"
)));

/// Reads a bitmap only in response to a paste command. Respect the exact
/// image dimensions rather than expanding or cropping it to the canvas.
#[must_use]
pub fn paste_image() -> Option<sue_core::RasterTile2D> {
    if crate::is_agent_session() {
        return None;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    if COPYING.load(std::sync::atomic::Ordering::Acquire) != 0 {
        return None;
    }
    #[cfg(target_os = "windows")]
    {
        clipboard::windows_image()
    }
    #[cfg(not(any(
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32",
        target_os = "windows"
    )))]
    {
        let image = arboard::Clipboard::new().ok()?.get_image().ok()?;
        let width = u32::try_from(image.width).ok()?;
        let height = u32::try_from(image.height).ok()?;
        if width == 0
            || height == 0
            || image.width.checked_mul(image.height)?.checked_mul(4)? != image.bytes.len()
        {
            return None;
        }
        sue_core::RasterTile2D::from_bytes(
            width,
            height,
            sue_core::PixelFormat::Rgba8,
            image.bytes.into_owned(),
        )
        .ok()
    }
    #[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
    {
        None
    }
}

// Check before even probing the path. It can refer to a network share.
fn allow_external_app() -> io::Result<()> {
    if crate::is_agent_session() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "opening external applications is disabled in agent sessions",
        ));
    }
    Ok(())
}

/// The system opener for files, folders and web addresses, where there is
/// one (desktops).
pub(crate) fn open_detached(target: &std::ffi::OsStr) -> io::Result<()> {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        open::that_detached(target)
    }
    #[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
    {
        let _ = target;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this device has no system opener wired up yet",
        ))
    }
}

/// Normalizes what a user typed into a URL bar: `example.com` becomes
/// `https://example.com`. Only `http` and `https` URLs are accepted, so a
/// URL bar can never launch a local program or file.
///
/// # Errors
/// [`io::ErrorKind::InvalidInput`] for empty text, other schemes, or text
/// with spaces or control characters.
pub fn web_url(text: &str) -> io::Result<String> {
    let text = text.trim();
    let invalid = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_owned());
    if text.is_empty() {
        return Err(invalid("the address is empty"));
    }
    if text.chars().any(|ch| ch.is_whitespace() || ch.is_control()) {
        return Err(invalid("addresses cannot contain spaces"));
    }
    let lower = text.to_ascii_lowercase();
    let url = if lower.starts_with("https://") || lower.starts_with("http://") {
        text.to_owned()
    } else if lower.contains("://")
        || lower.starts_with("file:")
        || lower.starts_with("javascript:")
    {
        return Err(invalid("only http and https addresses open"));
    } else {
        format!("https://{text}")
    };
    let host = url
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host.is_empty() || host.starts_with('.') {
        return Err(invalid("the address has no host"));
    }
    Ok(url)
}

/// Opens a web address in the system browser (see [`web_url`]).
///
/// # Errors
/// An invalid address, or the OS failing to start a browser.
pub fn open_url(text: &str) -> io::Result<String> {
    allow_external_app()?;
    let url = web_url(text)?;
    #[cfg(target_arch = "wasm32")]
    crate::web::page::open_url(&url)?;
    #[cfg(target_os = "android")]
    crate::android::open_url(&url).map_err(io::Error::other)?;
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    open_detached(url.as_ref())?;
    Ok(url)
}

/// Shows a folder in the system file manager.
///
/// # Errors
/// If `dir` is not a folder, or the OS fails to open it.
pub fn reveal_folder(dir: &Path) -> io::Result<()> {
    allow_external_app()?;
    if !dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is not a folder", dir.display()),
        ));
    }
    open_detached(dir.as_os_str())
}

/// Opens a document (a PDF to print, a picture) in the program the
/// system opens it with.
///
/// # Errors
/// If the file is gone, or the OS fails to open it.
pub fn open_document(path: &Path) -> io::Result<()> {
    allow_external_app()?;
    if !path.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is gone", path.display()),
        ));
    }
    open_detached(path.as_os_str())
}

/// Shows a file in the system file manager, selected in its folder where
/// the system allows it (Explorer and Finder do), else just its folder.
///
/// # Errors
/// If the file is gone, or the OS fails to open the file manager.
pub fn reveal_file(path: &Path) -> io::Result<()> {
    allow_external_app()?;
    if !path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{} is gone", path.display()),
        ));
    }
    if path.is_dir() {
        return open_detached(path.as_os_str());
    }
    if cfg!(target_os = "windows") {
        let mut select = std::ffi::OsString::from("/select,");
        select.push(path.as_os_str());
        std::process::Command::new("explorer.exe")
            .arg(select)
            .spawn()
            .map(|_| ())
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
    } else {
        let folder = path.parent().unwrap_or(path);
        open_detached(folder.as_os_str())
    }
}

/// The name of the file manager [`reveal_file`] shows files in, for
/// words such as "Show it in Explorer"; `None` where Sue cannot show a
/// file in one (phones, tablets and the browser).
#[must_use]
pub fn file_manager() -> Option<&'static str> {
    if crate::is_agent_session() {
        return None;
    }
    if cfg!(any(
        target_os = "android",
        target_os = "ios",
        target_arch = "wasm32"
    )) {
        None
    } else if cfg!(target_os = "windows") {
        Some("Explorer")
    } else if cfg!(target_os = "macos") {
        Some("Finder")
    } else {
        Some("the file manager")
    }
}

/// Where a file or folder is, in the words people know it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownPlace {
    /// Its name, e.g. `Picture.png`.
    pub name: String,
    /// The folder it is in, where the system can say it, e.g. `Download`
    /// or `Documents/Exports`.
    pub folder: Option<String>,
}

impl std::fmt::Display for ShownPlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.folder {
            Some(folder) => write!(f, "{} in {folder}", self.name),
            None => f.write_str(&self.name),
        }
    }
}

/// What people chose, for a path a system picker staged in Sue's cache
/// on a phone or tablet: writes to it go to that place (see
/// [`deliver_picked_files`]). `None` for every other path, so always on
/// desktops.
#[must_use]
pub fn shown_place(path: &Path) -> Option<ShownPlace> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        crate::picks::native_shown(path)
    }
    // In the browser a picked or saved file is known by its name alone:
    // the folder it came from or went to stays the browser's secret.
    #[cfg(target_arch = "wasm32")]
    {
        path.starts_with(crate::web::page::PICKED)
            .then(|| path.file_name())
            .flatten()
            .map(|name| ShownPlace {
                name: name.to_string_lossy().into_owned(),
                folder: None,
            })
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        let _ = path;
        None
    }
}

/// A path as people should read it: what they chose for a path a system
/// picker staged (see [`shown_place`]), else the path itself.
#[must_use]
pub fn shown_path(path: &Path) -> String {
    shown_place(path).map_or_else(|| path.display().to_string(), |shown| shown.to_string())
}

/// `true` for a path among the files a system picker staged in Sue's
/// cache (phones and tablets) that stands for nothing people chose, such
/// as a new file beside the copy of a document opened on its own: what is
/// written there stays in the cache, where people never see it. A new
/// file in a chosen folder is not one, as it goes to that folder. Always
/// `false` on desktops.
#[must_use]
pub fn stays_in_cache(path: &Path) -> bool {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        crate::picks::native_strands(path)
    }
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = path;
        false
    }
}

/// A file-type filter for the native dialogs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    /// What the user sees, e.g. `Rice files`.
    pub name: String,
    /// Extensions without the dot, e.g. `["suerice"]`.
    pub extensions: Vec<String>,
}

/// How a system file dialog answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Picking {
    /// The person chose this path.
    Chosen(PathBuf),
    /// The dialog closed without a choice.
    Cancelled,
    /// The dialog is open beside Sue (phones and tablets); its answer
    /// comes from [`poll_picks`].
    Waiting,
    /// The system could not show the dialog or hand the file over.
    Failed(String),
}

/// News from the system's file dialogs on phones and tablets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickNews {
    /// The dialog that said [`Picking::Waiting`] closed with this answer.
    Answered(Picking),
    /// A file written to a chosen path could not reach the place the
    /// person chose; what people should read.
    Failed(String),
}

/// Asks the person for one file or several to open with the system's
/// own dialog, on desktops: `Ok` holds what was chosen (never empty), in
/// the dialog's order. Phones, tablets and the browser choose one file,
/// as [`pick_open_file`] does.
///
/// # Errors
/// The answer when nothing was chosen here: cancelled, waiting for a
/// dialog beside Sue, or failed.
pub fn pick_open_files(
    title: &str,
    start: Option<&Path>,
    filters: &[FileFilter],
) -> Result<Vec<PathBuf>, Picking> {
    if crate::is_agent_session() {
        return Err(Picking::Cancelled);
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start.filter(|start| start.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        for filter in filters {
            dialog = dialog.add_filter(filter.name.clone(), &filter.extensions);
        }
        dialog
            .pick_files()
            .filter(|files| !files.is_empty())
            .ok_or(Picking::Cancelled)
    }
    #[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
    {
        match pick_open_file(title, start, filters) {
            Picking::Chosen(path) => Ok(vec![path]),
            other => Err(other),
        }
    }
}

/// Asks the person for a file to open with the system's own dialog.
/// Desktops block until it closes; phones and tablets answer
/// [`Picking::Waiting`] and copy the chosen document into Sue's cache,
/// where writes go back to it ([`deliver_picked_files`]).
#[must_use]
pub fn pick_open_file(title: &str, start: Option<&Path>, filters: &[FileFilter]) -> Picking {
    if crate::is_agent_session() {
        return Picking::Cancelled;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start.filter(|start| start.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        for filter in filters {
            dialog = dialog.add_filter(filter.name.clone(), &filter.extensions);
        }
        dialog
            .pick_file()
            .map_or(Picking::Cancelled, Picking::Chosen)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (title, start);
        crate::web::page::pick_open(&extensions(filters), false)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, start);
        crate::picks::native().show(crate::picks::Kind::Open, &extensions(filters), "")
    }
}

/// Asks the person for a folder with the system's own dialog. Desktops
/// block until it closes; phones and tablets answer [`Picking::Waiting`].
#[must_use]
pub fn pick_folder(title: &str, start: Option<&Path>) -> Picking {
    if crate::is_agent_session() {
        return Picking::Cancelled;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        let mut dialog = rfd::FileDialog::new().set_title(title);
        if let Some(start) = start.filter(|start| start.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        dialog
            .pick_folder()
            .map_or(Picking::Cancelled, Picking::Chosen)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (title, start);
        crate::web::page::pick_open(&[], true)
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, start);
        crate::picks::native().show(crate::picks::Kind::Folder, &[], "")
    }
}

/// Asks the person where to save a file with the system's own dialog.
/// Desktops block until it closes. Android asks first and answers
/// [`Picking::Waiting`]; iOS answers a path in Sue's cache at once and
/// asks where to export it once it is written. Either way, call
/// [`deliver_picked_files`] after writing.
#[must_use]
pub fn pick_save_file(
    title: &str,
    start: Option<&Path>,
    file_name: &str,
    filters: &[FileFilter],
) -> Picking {
    if crate::is_agent_session() {
        return Picking::Cancelled;
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        let mut dialog = rfd::FileDialog::new()
            .set_title(title)
            .set_file_name(file_name);
        if let Some(start) = start.filter(|start| start.is_dir()) {
            dialog = dialog.set_directory(start);
        }
        for filter in filters {
            dialog = dialog.add_filter(filter.name.clone(), &filter.extensions);
        }
        dialog
            .save_file()
            .map_or(Picking::Cancelled, Picking::Chosen)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (title, start);
        crate::web::page::pick_save(file_name, &extensions(filters))
    }
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let _ = (title, start);
        crate::picks::native().show(crate::picks::Kind::Save, &extensions(filters), file_name)
    }
}

/// Every extension the filters take, for the mobile and browser pickers,
/// which offer one list of kinds.
#[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32"))]
fn extensions(filters: &[FileFilter]) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for extension in filters.iter().flat_map(|filter| &filter.extensions) {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        if !extension.is_empty() && !all.contains(&extension) {
            all.push(extension);
        }
    }
    all
}

/// Answers of dialogs that said [`Picking::Waiting`], and files that
/// could not reach the place chosen for them. Always empty on desktops.
#[must_use]
pub fn poll_picks() -> Vec<PickNews> {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        crate::picks::native().poll()
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::page::poll()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        Vec::new()
    }
}

/// Hands files written to chosen paths over to the place the person
/// chose, where the system keeps that place apart from Sue (Android's
/// documents, iOS's Files). Call it after writing; it only looks at the
/// files picks staged, and does nothing on desktops.
pub fn deliver_picked_files() {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    crate::picks::native().deliver();
    #[cfg(target_arch = "wasm32")]
    crate::web::page::deliver();
}

/// `true` while a system dialog is open beside Sue or a picked file is
/// being copied, so the caller keeps calling [`poll_picks`]. Never on
/// desktops.
#[must_use]
pub fn picks_busy() -> bool {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        crate::picks::native().busy()
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::web::page::busy()
    }
    #[cfg(not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_bars_only_open_web_addresses() {
        assert_eq!(web_url("docs.rs").unwrap(), "https://docs.rs");
        assert_eq!(
            web_url("  http://example.com/a?b ").unwrap(),
            "http://example.com/a?b"
        );
        for bad in [
            "",
            "file:///C:/Windows/system32/calc.exe",
            "javascript:alert(1)",
            "ftp://example.com",
            "two words",
            "https://",
            "https:///path",
        ] {
            assert!(web_url(bad).is_err(), "{bad:?} must be rejected");
        }
    }

    #[test]
    fn desktops_show_paths_as_they_are() {
        let path = std::env::temp_dir().join("Picture.png");
        assert_eq!(shown_place(&path), None);
        assert_eq!(shown_path(&path), path.display().to_string());
        assert!(file_manager().is_some());
        let shown = ShownPlace {
            name: "Picture.png".to_owned(),
            folder: None,
        };
        assert_eq!(shown.to_string(), "Picture.png");
    }
}
