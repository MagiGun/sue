//! Sue's own updates, from the GitHub releases of MagiGun/sue: asking for
//! the latest release, telling whether it is newer than this build, choosing
//! the file made for this system and how it was installed, downloading it
//! in the background (checked against the release's `SHA256SUMS.txt`) and
//! handing it to the system: the setup program on Windows, the disk image
//! on macOS, the package installer on Android, or a new AppImage in place
//! of the running one on Linux. Everything else opens the release page or
//! names the package manager's command.
//!
//! The checking and the choosing are plain functions of a [`Release`], an
//! [`Install`] and an architecture, so every system's choice is tested on
//! any machine. Specification: `HUMANZ.md` §5.5.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Where the latest release is described (GitHub's REST API).
pub const LATEST_RELEASE_API: &str = "https://api.github.com/repos/MagiGun/sue/releases/latest";

/// The latest release's page, for people.
pub const LATEST_RELEASE_PAGE: &str = "https://github.com/MagiGun/sue/releases/latest";

/// The file in every release listing each file's SHA-256.
pub const SUMS: &str = "SHA256SUMS.txt";

/// One file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// Its file name, such as `Sue-0.0.4-windows-x64-setup.exe`.
    pub name: String,
    /// Where to download it.
    pub url: String,
    /// Its size in bytes, as GitHub says.
    pub size: u64,
}

/// A release of Sue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    /// Its tag, such as `v0.0.4`.
    pub tag: String,
    /// Its title.
    pub name: String,
    /// Its notes (Markdown).
    pub notes: String,
    /// Its page, for people.
    pub page: String,
    /// Its files.
    pub assets: Vec<Asset>,
    /// When it was published, in seconds since 1970 (GitHub's
    /// `published_at`), when the release says.
    pub published: Option<u64>,
}

impl Release {
    /// Reads GitHub's description of a release.
    ///
    /// # Errors
    /// When the text is not JSON or has no tag.
    pub fn parse(json: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(json).map_err(|error| error.to_string())?;
        let text = |value: &serde_json::Value, key: &str| {
            value
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned()
        };
        let tag = text(&value, "tag_name");
        if tag.is_empty() {
            return Err("the release has no tag".to_owned());
        }
        let assets = value
            .get("assets")
            .and_then(serde_json::Value::as_array)
            .map(|assets| {
                assets
                    .iter()
                    .map(|asset| Asset {
                        name: text(asset, "name"),
                        url: text(asset, "browser_download_url"),
                        size: asset
                            .get("size")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                    })
                    .filter(|asset| !asset.name.is_empty() && !asset.url.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let page = text(&value, "html_url");
        Ok(Self {
            name: text(&value, "name"),
            notes: text(&value, "body"),
            page: if page.is_empty() {
                LATEST_RELEASE_PAGE.to_owned()
            } else {
                page
            },
            published: unix_seconds(&text(&value, "published_at")),
            tag,
            assets,
        })
    }

    /// Its version: the tag without the `v`.
    #[must_use]
    pub fn version(&self) -> &str {
        self.tag.strip_prefix('v').unwrap_or(&self.tag)
    }

    /// The file named `name`.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }
}

/// The seconds since 1970 of a time as GitHub writes it
/// (`2026-11-17T12:36:09Z`, always in UTC).
#[must_use]
pub fn unix_seconds(time: &str) -> Option<u64> {
    let time = time.trim().strip_suffix('Z')?;
    let (date, clock) = time.split_once('T')?;
    let mut date = date.split('-').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let mut clock = clock
        .split(':')
        .map(|part| part.split('.').next().unwrap_or(part).parse::<i64>());
    let (hour, minute, second) = (
        clock.next()?.ok()?,
        clock.next()?.ok()?,
        clock.next()?.ok()?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days from 1970-01-01 to a date of the Gregorian calendar.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// `true` when `release`, the latest one GitHub has, is an update for a
/// copy of Sue that reports the version `current` and was built at
/// `built` (seconds since 1970).
///
/// The version numbers alone cannot tell. Sue's releases went 0.0.7,
/// 0.0.71 to 0.0.75 and then 0.0.8, which reads as "the next one" to
/// people but sorts below 0.0.75 as a semantic version (8 is less than
/// 75), so [`is_newer`] kept 0.0.75 from ever seeing 0.0.8. So the order
/// of the numbers no longer decides alone:
///
/// - the same version (whatever the build metadata) is never an update;
/// - a release published after this copy was built is one, whatever its
///   number: GitHub's latest release is the newest by date, so a
///   different one made after this copy is newer than it;
/// - a release published before this copy was built is not (a build of a
///   version on its way to release is not sent back to the last one);
/// - when either date is unknown the package numbers decide, as they used to.
///
/// 0.0.81 reaches everyone both ways. Copies already out use the old
/// rule, and 0.0.81 is above 0.0.8 and above 0.0.75 as a semantic version
/// (81 is more than 8 and more than 75). Copies from here on use this
/// rule, and 0.0.81 is published after both were built.
#[must_use]
pub fn is_update(release: &Release, current: &str, built: Option<u64>) -> bool {
    let bare = |text: &str| {
        let text = text.trim().trim_start_matches('v');
        text.split('+').next().unwrap_or(text).to_owned()
    };
    if bare(&release.tag) == bare(current) {
        return false;
    }
    match (release.published, built) {
        (Some(published), Some(built)) => published > built,
        _ => {
            // Use the installer ordering only when dates are missing.
            // Keep is_newer a plain semantic version comparison.
            let order = |text: &str| {
                let plain = bare(text);
                let mut pair =
                    include_str!("../../../packaging/package-version.txt").split_whitespace();
                match (pair.next(), pair.next()) {
                    (Some(public), Some(package)) if plain == public => package.to_owned(),
                    _ => plain,
                }
            };
            is_newer(&order(&release.tag), &order(current))
        }
    }
}

/// `true` when `release` (a tag or version, such as `v0.0.5`) is newer than
/// `current`, the version this build reports. A development build after a
/// release (`0.0.4+dev.3`) counts as newer than that release, so it is
/// not offered the release it was built after. Anything unreadable is not
/// newer.
#[must_use]
pub fn is_newer(release: &str, current: &str) -> bool {
    let read = |text: &str| {
        let mut version = semver::Version::parse(text.trim().trim_start_matches('v')).ok()?;
        version.build = semver::BuildMetadata::EMPTY;
        Some(version)
    };
    match (read(release), read(current)) {
        (Some(release), Some(current)) => release > current,
        _ => false,
    }
}

/// How this copy of Sue was installed, which decides how it updates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// Windows, from the setup program or the .msi (also winget's), in
    /// Program Files.
    WindowsSetup,
    /// Windows, unpacked from the portable zip.
    WindowsPortable,
    /// Windows, through Scoop.
    Scoop,
    /// macOS, the app from the disk image.
    MacApp,
    /// Linux, an AppImage at this path.
    AppImage(PathBuf),
    /// Linux, the Flatpak.
    Flatpak,
    /// Linux, the .deb.
    Deb,
    /// Linux, the .rpm.
    Rpm,
    /// Linux, the Arch package (`sue-bin`).
    Arch,
    /// Linux, unpacked from the tarball.
    LinuxFiles,
    /// FreeBSD and other systems, unpacked from a tarball.
    Unpacked,
    /// Android, the APK.
    Android,
    /// iOS and iPadOS.
    Ios,
    /// The browser.
    Browser,
}

impl Install {
    /// How this copy was installed. `SUE_UPDATE_AS` (`setup`, `portable`,
    /// `scoop`, `appimage`, `deb` and the other names of
    /// [`Install::from_name`]) overrides it, to try another way of
    /// updating.
    #[must_use]
    pub fn detect() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(install) = std::env::var("SUE_UPDATE_AS")
            .ok()
            .and_then(|name| Self::from_name(&name))
        {
            return install;
        }
        detect()
    }

    /// The install named `name`, as `SUE_UPDATE_AS` gives it. An AppImage
    /// is the one in `APPIMAGE`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "setup" | "msi" | "winget" => Self::WindowsSetup,
            "portable" => Self::WindowsPortable,
            "scoop" => Self::Scoop,
            "mac" | "macos" | "dmg" => Self::MacApp,
            "appimage" => Self::AppImage(PathBuf::from(std::env::var_os("APPIMAGE")?)),
            "flatpak" => Self::Flatpak,
            "deb" => Self::Deb,
            "rpm" => Self::Rpm,
            "arch" | "aur" => Self::Arch,
            "tarball" | "linux" => Self::LinuxFiles,
            "unpacked" | "freebsd" => Self::Unpacked,
            "android" | "apk" => Self::Android,
            "ios" => Self::Ios,
            "browser" | "web" => Self::Browser,
            _ => return None,
        })
    }
}

#[cfg(target_os = "windows")]
fn detect() -> Install {
    let Ok(exe) = std::env::current_exe() else {
        return Install::WindowsPortable;
    };
    let exe = exe.to_string_lossy().to_lowercase().replace('/', "\\");
    if exe.contains("\\scoop\\apps\\") {
        return Install::Scoop;
    }
    let installed = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .any(|dir| {
            let dir = dir.to_lowercase();
            exe.starts_with(&format!("{}\\", dir.trim_end_matches('\\')))
        });
    if installed {
        Install::WindowsSetup
    } else {
        Install::WindowsPortable
    }
}

#[cfg(target_os = "linux")]
fn detect() -> Install {
    if let Some(path) = std::env::var_os("APPIMAGE") {
        return Install::AppImage(PathBuf::from(path));
    }
    if std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists() {
        return Install::Flatpak;
    }
    let packaged = std::env::current_exe().is_ok_and(|exe| exe.starts_with("/usr"));
    if packaged {
        if Path::new("/var/lib/dpkg/info/sue.list").exists() {
            return Install::Deb;
        }
        let pacman = std::fs::read_dir("/var/lib/pacman/local").is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.file_name().to_string_lossy().starts_with("sue-bin-"))
        });
        if pacman {
            return Install::Arch;
        }
        if Path::new("/var/lib/rpm").exists() || Path::new("/usr/lib/sysimage/rpm").exists() {
            return Install::Rpm;
        }
    }
    Install::LinuxFiles
}

#[cfg(target_os = "macos")]
fn detect() -> Install {
    Install::MacApp
}

#[cfg(target_os = "android")]
fn detect() -> Install {
    Install::Android
}

#[cfg(target_os = "ios")]
fn detect() -> Install {
    Install::Ios
}

#[cfg(target_arch = "wasm32")]
fn detect() -> Install {
    Install::Browser
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "macos",
    target_os = "android",
    target_os = "ios",
    target_arch = "wasm32"
)))]
fn detect() -> Install {
    Install::Unpacked
}

/// How to update from one install to a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// Download this file and hand it to the system: the setup program on
    /// Windows, the disk image on macOS, the package installer on Android.
    Run(Asset),
    /// Download this AppImage and put it in place of the one at `path`.
    AppImage {
        /// The new AppImage.
        asset: Asset,
        /// The running one.
        path: PathBuf,
    },
    /// Download this package and install it with `command` followed by
    /// its path (see [`package_command`]).
    Package {
        /// The package.
        asset: Asset,
        /// The package manager's command, such as `sudo apt install`.
        command: String,
    },
    /// The package manager updates Sue with this command.
    Command(String),
    /// Open the release page and download it by hand.
    Page,
    /// Always the newest already (the browser).
    Current,
}

/// The architecture names a release's files use for `arch`
/// (`std::env::consts::ARCH`): Windows', Debian's and everyone else's.
fn arch_names(arch: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match arch {
        "x86_64" => ("x64", "amd64", "x86_64"),
        "x86" => ("x86", "i386", "x86"),
        "aarch64" => ("arm64", "arm64", "aarch64"),
        "riscv64" => ("riscv64", "riscv64", "riscv64"),
        _ => return None,
    })
}

/// How `install`, on a processor of `arch` (`std::env::consts::ARCH`),
/// updates to `release`. When the release lacks the file it needs, the
/// release page.
#[must_use]
pub fn plan(release: &Release, install: &Install, arch: &str) -> Plan {
    let version = release.version();
    let (windows, debian, other) = arch_names(arch).unwrap_or(("", "", ""));
    let file = |name: String| release.asset(&name).cloned();
    let package = |name: String, command: &str| {
        file(name).map(|asset| Plan::Package {
            asset,
            command: command.to_owned(),
        })
    };
    let chosen = match install {
        Install::WindowsSetup => {
            file(format!("Sue-{version}-windows-{windows}-setup.exe")).map(Plan::Run)
        }
        Install::Scoop => Some(Plan::Command("scoop update sue".to_owned())),
        Install::MacApp => file(format!("Sue-{version}-macos-universal.dmg")).map(Plan::Run),
        Install::AppImage(path) => {
            file(format!("Sue-{version}-linux-{other}.AppImage")).map(|asset| Plan::AppImage {
                asset,
                path: path.clone(),
            })
        }
        Install::Flatpak => package(
            format!("Sue-{version}-linux-{other}.flatpak"),
            "flatpak install --reinstall",
        ),
        Install::Deb => package(
            format!("Sue-{version}-linux-{debian}.deb"),
            "sudo apt install",
        ),
        Install::Rpm => package(
            format!("Sue-{version}-linux-{other}.rpm"),
            "sudo dnf install",
        ),
        Install::Arch => package(
            format!("Sue-{version}-linux-{other}.pkg.tar.zst"),
            "sudo pacman -U",
        ),
        Install::Android => file(format!("Sue-{version}-android.apk")).map(Plan::Run),
        Install::Browser => Some(Plan::Current),
        Install::WindowsPortable | Install::LinuxFiles | Install::Unpacked | Install::Ios => None,
    };
    chosen.unwrap_or(Plan::Page)
}

/// The command that installs a downloaded package: `command` and the
/// package's path, quoted for a shell.
#[must_use]
pub fn package_command(command: &str, path: &Path) -> String {
    let path = path.to_string_lossy().replace('\'', "'\\''");
    format!("{command} '{path}'")
}

/// The SHA-256 that `sums` (a `SHA256SUMS.txt`, lines of a hex digest and
/// a file name) gives for `name`, in lower case.
#[must_use]
pub fn sum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (digest, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start().trim_start_matches('*');
        (file == name && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| digest.to_ascii_lowercase())
    })
}

/// Whether a downloaded file whose SHA-256 is `digest` is the one the
/// release's sums list as `expected`: anything else is refused, so a
/// damaged or swapped installer never runs.
///
/// # Errors
/// Says which file does not match, and its digest.
pub fn matches_sum(name: &str, digest: &str, expected: &str) -> Result<(), String> {
    if digest.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "{name} does not match {SUMS} (its SHA-256 is {digest}), so it was thrown away"
        ))
    }
}

/// Work done on a thread, whose answer is taken once.
pub struct Job<T> {
    answer: Arc<Mutex<Option<T>>>,
}

impl<T> Job<T> {
    /// The answer, once there is one (it is taken: later calls are `None`).
    #[must_use]
    pub fn take(&self) -> Option<T> {
        self.answer.lock().ok()?.take()
    }

    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(dead_code, reason = "only the browser answers at once")
    )]
    pub(crate) fn done(answer: T) -> Self {
        Self {
            answer: Arc::new(Mutex::new(Some(answer))),
        }
    }
}

impl<U: Send + 'static> Job<Result<U, String>> {
    #[cfg_attr(
        target_arch = "wasm32",
        allow(dead_code, reason = "the browser downloads nothing")
    )]
    pub(crate) fn spawn(work: impl FnOnce() -> Result<U, String> + Send + 'static) -> Self {
        let answer = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&answer);
        let started = std::thread::Builder::new()
            .name("sue-update".to_owned())
            .spawn(move || {
                let value = work();
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(value);
                }
            });
        if let Err(error) = started
            && let Ok(mut slot) = answer.lock()
        {
            *slot = Some(Err(error.to_string()));
        }
        Self { answer }
    }
}

/// Asks GitHub for the latest release, on a thread. `user_agent` names
/// the asker, such as `Sue/0.0.4`.
#[must_use]
pub fn check_latest(user_agent: &str) -> Job<Result<Release, String>> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let user_agent = user_agent.to_owned();
        Job::spawn(move || {
            let text = net::get_text(&user_agent, LATEST_RELEASE_API)?;
            Release::parse(&text)
        })
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = user_agent;
        Job::done(Err("the browser always runs the newest Sue".to_owned()))
    }
}

/// A download running on a thread.
pub struct Download {
    received: Arc<AtomicU64>,
    total: Arc<AtomicU64>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    answer: Job<Result<PathBuf, String>>,
}

impl Download {
    /// Bytes received so far, and of how many (0 while unknown).
    #[must_use]
    pub fn progress(&self) -> (u64, u64) {
        (
            self.received.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// Where the checked file is, or why there is none, once it is done.
    #[must_use]
    pub fn take(&self) -> Option<Result<PathBuf, String>> {
        self.answer.take()
    }

    /// Stops the download: it ends at its next piece, and the part it
    /// had is removed. Its answer is then the error [`CANCELLED`].
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

/// What a cancelled download answers.
pub const CANCELLED: &str = "cancelled";

/// Downloads `asset` of `release` into `dir`, on a thread, and checks it
/// against the release's `SHA256SUMS.txt`: a file it does not list, or
/// whose digest differs, is thrown away.
#[must_use]
pub fn download(release: &Release, asset: &Asset, dir: &Path, user_agent: &str) -> Download {
    let received = Arc::new(AtomicU64::new(0));
    let total = Arc::new(AtomicU64::new(asset.size));
    let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(not(target_arch = "wasm32"))]
    let answer = {
        let stop = Arc::clone(&cancelled);
        let sums = release.asset(SUMS).cloned();
        let asset = asset.clone();
        let dir = dir.to_path_buf();
        let user_agent = user_agent.to_owned();
        let (received, total) = (Arc::clone(&received), Arc::clone(&total));
        Job::spawn(move || {
            let sums = sums.ok_or_else(|| format!("the release has no {SUMS}"))?;
            let sums = net::get_text(&user_agent, &sums.url)?;
            let expected = sum_for(&sums, &asset.name)
                .ok_or_else(|| format!("{SUMS} does not list {}", asset.name))?;
            if stop.load(Ordering::Relaxed) {
                return Err(CANCELLED.to_owned());
            }
            net::get_file(
                &user_agent,
                &asset,
                &dir,
                &expected,
                &received,
                &total,
                &|| stop.load(Ordering::Relaxed),
            )
        })
    };
    #[cfg(target_arch = "wasm32")]
    let answer = {
        let _ = (release, dir, user_agent);
        Job::done(Err("the browser always runs the newest Sue".to_owned()))
    };
    Download {
        received,
        total,
        cancelled,
        answer,
    }
}

/// Hands a downloaded update to the system: runs the setup program on
/// Windows, opens the disk image on macOS and gives the APK to the
/// package installer on Android.
///
/// # Errors
/// When the system cannot start it, or on systems that update otherwise.
pub fn run_update(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(path).spawn().map(|_| ())
    }
    #[cfg(target_os = "macos")]
    {
        crate::os::open_detached(path.as_os_str())
    }
    #[cfg(target_os = "android")]
    {
        crate::android::install_package(path).map_err(io::Error::other)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "android")))]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this system updates Sue another way",
        ))
    }
}

/// What the system's package installer said about an update handed to it
/// with [`run_update`] (Android's tells Sue; the others do not).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installed {
    /// The person cancelled it, or would not let Sue install apps.
    Cancelled,
    /// The Sue already installed was signed with another key, so Android
    /// will not put this one over it.
    Conflict,
    /// It failed, and why.
    Failed(String),
}

/// The package installer's answer about the last update handed to it, once
/// it has one (Android only; `None` elsewhere and while it is still busy).
#[must_use]
pub fn installed() -> Option<Installed> {
    #[cfg(target_os = "android")]
    {
        crate::android::install_answer().map(|answer| match answer.as_str() {
            "" => Installed::Cancelled,
            "conflict" => Installed::Conflict,
            _ => Installed::Failed(answer),
        })
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// Puts a downloaded AppImage (`new`, beside the old one) in place of the
/// running one at `path` and starts it.
///
/// # Errors
/// When it cannot be made runnable, moved or started.
pub fn replace_appimage(new: &Path, path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(new, path)?;
        std::process::Command::new(path).spawn().map(|_| ())
    }
    #[cfg(not(unix))]
    {
        let _ = (new, path);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "AppImages are for Linux",
        ))
    }
}

/// The SHA-256 of the file at `path`, in lowercase hex.
///
/// # Errors
///
/// When the file cannot be read.
pub fn sha256_of(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let bytes = crate::fs::read(path)?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// The file name a download of `url` keeps: the last part of its path,
/// its `%` escapes undone and anything a file name cannot hold made `_`;
/// `download` when the path ends in nothing.
#[must_use]
pub fn file_name_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next().unwrap_or("");
    let mut bytes = Vec::with_capacity(last.len());
    let raw = last.as_bytes();
    let mut at = 0;
    while at < raw.len() {
        if raw[at] == b'%'
            && let Some(hex) = last.get(at + 1..at + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            bytes.push(byte);
            at += 3;
            continue;
        }
        bytes.push(if raw[at] == b'+' { b' ' } else { raw[at] });
        at += 1;
    }
    let name: String = String::from_utf8_lossy(&bytes)
        .chars()
        .map(|ch| {
            if ch.is_control() || r#"\/:*?"<>|"#.contains(ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let name = name.trim().trim_matches('.').to_owned();
    if name.is_empty() {
        "download".to_owned()
    } else {
        name
    }
}

/// Downloads `url` into `dir` (at most 1 GiB), right here: call it from a
/// background job. `progress` hears how far along it is (0 to 1, when the
/// size is known); it stops when `cancelled` says so. The file keeps the
/// name the server gives it, else [`file_name_of`] the link, and is
/// written as a `.part` file renamed once whole.
///
/// # Errors
/// If the link cannot be read, is not `https` or `http`, is too large, or
/// the file cannot be written; or when cancelled.
pub fn download_link(
    url: &str,
    dir: &Path,
    user_agent: &str,
    progress: &dyn Fn(f32),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("a download link starts with https://".to_owned());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        net::get_link(url, dir, user_agent, progress, cancelled)
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (dir, user_agent, progress, cancelled);
        Err("the browser cannot download files for Sue".to_owned())
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod net {
    //! HTTPS through `ureq` (rustls).

    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use sha2::{Digest, Sha256};

    use super::Asset;

    fn agent(user_agent: &str) -> ureq::Agent {
        ureq::Agent::config_builder()
            .user_agent(user_agent)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .into()
    }

    /// A text file (at most a few MiB).
    pub(super) fn get_text(user_agent: &str, url: &str) -> Result<String, String> {
        agent(user_agent)
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|error| error.to_string())?
            .body_mut()
            .read_to_string()
            .map_err(|error| error.to_string())
    }

    /// The largest file a link may bring: 1 GiB.
    const LINK_LIMIT: u64 = 1024 * 1024 * 1024;

    /// The name in a `Content-Disposition` header, if it gives one.
    fn disposed_name(header: &str) -> Option<String> {
        let at = header.find("filename=")?;
        let name = header[at + "filename=".len()..]
            .split(';')
            .next()?
            .trim()
            .trim_matches('"');
        (!name.is_empty()).then(|| super::file_name_of(name))
    }

    /// See [`super::download_link`].
    pub(super) fn get_link(
        url: &str,
        dir: &Path,
        user_agent: &str,
        progress: &dyn Fn(f32),
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PathBuf, String> {
        let fail = |error: &dyn std::fmt::Display| error.to_string();
        std::fs::create_dir_all(dir).map_err(|error| fail(&error))?;
        let mut response = agent(user_agent)
            .get(url)
            .call()
            .map_err(|error| fail(&error))?;
        let total = response.body().content_length().unwrap_or(0);
        if total > LINK_LIMIT {
            return Err(format!("the file is over 1 GiB ({total} bytes)"));
        }
        let name = response
            .headers()
            .get("content-disposition")
            .and_then(|value| value.to_str().ok())
            .and_then(disposed_name)
            .unwrap_or_else(|| super::file_name_of(url));
        let path = dir.join(&name);
        let part = dir.join(format!("{name}.part"));
        let mut file = std::fs::File::create(&part).map_err(|error| fail(&error))?;
        let mut reader = response.body_mut().as_reader();
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut received = 0_u64;
        let copied = loop {
            if cancelled() {
                break Err("cancelled".to_owned());
            }
            let read = match reader.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => break Err(fail(&error)),
            };
            received += read as u64;
            if received > LINK_LIMIT {
                break Err("the file is over 1 GiB".to_owned());
            }
            if let Err(error) = file.write_all(&buffer[..read]) {
                break Err(fail(&error));
            }
            if total > 0 {
                progress((received as f32 / total as f32).min(1.0));
            }
        };
        let flushed = copied.and_then(|()| file.sync_all().map_err(|error| fail(&error)));
        drop(file);
        if let Err(error) = flushed {
            let _ = std::fs::remove_file(&part);
            return Err(error);
        }
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&part, &path).map_err(|error| fail(&error))?;
        progress(1.0);
        Ok(path)
    }

    /// Downloads `asset` into `dir` as a `.part` file, renamed to its own
    /// name once its SHA-256 is `expected`.
    pub(super) fn get_file(
        user_agent: &str,
        asset: &Asset,
        dir: &Path,
        expected: &str,
        received: &AtomicU64,
        total: &AtomicU64,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<PathBuf, String> {
        let fail = |error: &dyn std::fmt::Display| error.to_string();
        std::fs::create_dir_all(dir).map_err(|error| fail(&error))?;
        let mut response = agent(user_agent)
            .get(&asset.url)
            .call()
            .map_err(|error| fail(&error))?;
        if let Some(length) = response.body().content_length() {
            total.store(length, Ordering::Relaxed);
        }
        let part = dir.join(format!("{}.part", asset.name));
        let mut file = std::fs::File::create(&part).map_err(|error| fail(&error))?;
        let mut reader = response.body_mut().as_reader();
        let mut hasher = Sha256::new();
        let mut buffer = vec![0_u8; 64 * 1024];
        let copied = loop {
            if cancelled() {
                break Err(super::CANCELLED.to_owned());
            }
            let read = match reader.read(&mut buffer) {
                Ok(0) => break Ok(()),
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => break Err(fail(&error)),
            };
            hasher.update(&buffer[..read]);
            if let Err(error) = file.write_all(&buffer[..read]) {
                break Err(fail(&error));
            }
            received.fetch_add(read as u64, Ordering::Relaxed);
        };
        let flushed = copied.and_then(|()| file.sync_all().map_err(|error| fail(&error)));
        drop(file);
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let checked = flushed.and_then(|()| super::matches_sum(&asset.name, &digest, expected));
        if let Err(error) = checked {
            let _ = std::fs::remove_file(&part);
            return Err(error);
        }
        let path = dir.join(&asset.name);
        let _ = std::fs::remove_file(&path);
        std::fs::rename(&part, &path).map_err(|error| fail(&error))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cancelled update download stops in the middle and leaves no
    /// file and no part behind.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_cancelled_update_download_stops_and_leaves_nothing() {
        use std::io::{BufRead, BufReader, Write};

        let body: Vec<u8> = (0..3_000_000_u32).map(|at| at as u8).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let base = format!("http://{}", listener.local_addr().expect("an address"));
        let sums = format!("{}  Sue-setup.exe\n", "0".repeat(64));
        let served = body.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().expect("a clone"));
                let mut first = String::new();
                let _ = reader.read_line(&mut first);
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                }
                let content: &[u8] = if first.contains("SHA256SUMS") {
                    sums.as_bytes()
                } else {
                    &served
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    content.len()
                );
                let _ = stream.write_all(head.as_bytes());
                for piece in content.chunks(4096) {
                    if stream.write_all(piece).is_err() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        });
        let asset = Asset {
            name: "Sue-setup.exe".to_owned(),
            url: format!("{base}/Sue-setup.exe"),
            size: body.len() as u64,
        };
        let release = Release {
            tag: "v9.9.9".to_owned(),
            name: String::new(),
            notes: String::new(),
            page: String::new(),
            published: None,
            assets: vec![
                asset.clone(),
                Asset {
                    name: SUMS.to_owned(),
                    url: format!("{base}/{SUMS}"),
                    size: 80,
                },
            ],
        };
        let dir = std::env::temp_dir().join(format!("sue-update-cancel-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let download = download(&release, &asset, &dir, "Sue/test");
        let started = crate::time::Instant::now();
        while download.progress().0 == 0 {
            assert!(download.take().is_none(), "ended before anything arrived");
            assert!(started.elapsed().as_secs() < 20, "nothing arrived");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        download.cancel();
        let answer = loop {
            if let Some(answer) = download.take() {
                break answer;
            }
            assert!(started.elapsed().as_secs() < 20, "the download went on");
            std::thread::sleep(std::time::Duration::from_millis(2));
        };
        assert_eq!(answer, Err(CANCELLED.to_owned()));
        assert!(download.progress().0 < body.len() as u64);
        let left: Vec<_> = std::fs::read_dir(&dir)
            .map(|entries| entries.flatten().map(|entry| entry.file_name()).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "left {left:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_keep_a_clean_name_from_their_link() {
        assert_eq!(
            file_name_of("https://example.com/packs/Free%20Brushes%20v2.zip?dl=1"),
            "Free Brushes v2.zip"
        );
        assert_eq!(
            file_name_of("https://example.com/a/b/ink.sut#top"),
            "ink.sut"
        );
        assert_eq!(file_name_of("https://example.com/"), "download");
        assert_eq!(
            file_name_of("https://example.com/bad%3Aname%2F.abr"),
            "bad_name_.abr"
        );
        assert!(
            download_link(
                "ftp://example.com/x.zip",
                Path::new("."),
                "Sue",
                &|_| {},
                &|| false
            )
            .is_err()
        );
    }

    /// The files of v0.0.4, as GitHub listed them.
    const V004: &[&str] = &[
        "PKGBUILD",
        "SHA256SUMS.txt",
        "Sue-0.0.4-android.apk",
        "Sue-0.0.4-freebsd-x86_64.tar.gz",
        "Sue-0.0.4-ios-simulator.zip",
        "Sue-0.0.4-ios-unsigned.ipa",
        "Sue-0.0.4-linux-aarch64.AppImage",
        "Sue-0.0.4-linux-aarch64.AppImage.zsync",
        "Sue-0.0.4-linux-aarch64.flatpak",
        "Sue-0.0.4-linux-aarch64.pkg.tar.zst",
        "Sue-0.0.4-linux-aarch64.rpm",
        "Sue-0.0.4-linux-aarch64.tar.gz",
        "Sue-0.0.4-linux-amd64.deb",
        "Sue-0.0.4-linux-arm64.deb",
        "Sue-0.0.4-linux-riscv64.deb",
        "Sue-0.0.4-linux-riscv64.rpm",
        "Sue-0.0.4-linux-riscv64.tar.gz",
        "Sue-0.0.4-linux-x86_64.AppImage",
        "Sue-0.0.4-linux-x86_64.AppImage.zsync",
        "Sue-0.0.4-linux-x86_64.flatpak",
        "Sue-0.0.4-linux-x86_64.pkg.tar.zst",
        "Sue-0.0.4-linux-x86_64.rpm",
        "Sue-0.0.4-linux-x86_64.tar.gz",
        "Sue-0.0.4-macos-universal.dmg",
        "Sue-0.0.4-windows-arm64-portable.zip",
        "Sue-0.0.4-windows-arm64-setup.exe",
        "Sue-0.0.4-windows-arm64.msi",
        "Sue-0.0.4-windows-x64-portable.zip",
        "Sue-0.0.4-windows-x64-setup.exe",
        "Sue-0.0.4-windows-x64.msi",
        "Sue-0.0.4-windows-x86-portable.zip",
        "Sue-0.0.4-windows-x86-setup.exe",
        "Sue-0.0.4-windows-x86.msi",
        "Sue-cli-0.0.4-macos-universal.zip",
        "sue.json",
    ];

    fn v004() -> Release {
        let assets: Vec<String> = V004
            .iter()
            .map(|name| {
                format!(
                    r#"{{"name":"{name}","size":7,"browser_download_url":"https://github.com/MagiGun/sue/releases/download/v0.0.4/{name}"}}"#
                )
            })
            .collect();
        let json = format!(
            r#"{{"tag_name":"v0.0.4","name":"Sue 0.0.4","body":"Notes","html_url":"https://github.com/MagiGun/sue/releases/tag/v0.0.4","assets":[{}]}}"#,
            assets.join(",")
        );
        Release::parse(&json).expect("a release")
    }

    fn chosen(install: &Install, arch: &str) -> Option<String> {
        match plan(&v004(), install, arch) {
            Plan::Run(asset) | Plan::AppImage { asset, .. } | Plan::Package { asset, .. } => {
                Some(asset.name)
            }
            Plan::Command(command) => Some(command),
            Plan::Page => None,
            Plan::Current => Some("current".to_owned()),
        }
    }

    #[test]
    fn reads_a_release() {
        let release = v004();
        assert_eq!(release.tag, "v0.0.4");
        assert_eq!(release.version(), "0.0.4");
        assert_eq!(release.name, "Sue 0.0.4");
        assert_eq!(release.notes, "Notes");
        assert_eq!(release.assets.len(), 35);
        assert_eq!(release.asset("sue.json").map(|asset| asset.size), Some(7));
        assert!(Release::parse("{}").is_err());
        assert!(Release::parse("not json").is_err());
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.0.5", "0.0.4"));
        assert!(is_newer("0.1.0", "0.0.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.0.4", "0.0.4"));
        assert!(!is_newer("v0.0.3", "0.0.4"));
        // A development build after a release counts as newer than it.
        assert!(!is_newer("v0.0.4", "0.0.4+dev.3"));
        assert!(is_newer("v0.0.5", "0.0.4+dev.3"));
        // A prerelease comes before its release.
        assert!(is_newer("v0.0.5", "0.0.5-rc.1"));
        assert!(!is_newer("v0.0.5-rc.1", "0.0.5"));
        // Nothing unreadable is newer.
        assert!(!is_newer("nightly", "0.0.4"));
        assert!(!is_newer("v0.0.5", "dev"));
    }

    #[test]
    fn absent_dates_use_install_order_only_for_the_reserved_label() {
        let mut release = v004();
        release.tag = "v0.0.9".into();
        release.published = None;
        assert!(is_update(&release, "0.0.83", None));
        assert!(!is_update(&release, "0.0.9+dev.7", Some(2)));
        assert!(!is_update(&release, "0.0.91", None));
        release.published = Some(1);
        assert!(!is_update(&release, "0.0.83", Some(2)));
        assert!(is_update(&release, "0.0.83", None));
        release.tag = "0.0.83".into();
        assert!(!is_update(&release, "0.0.9", None));
        release.tag = "v0.0.91".into();
        assert!(is_update(&release, "0.0.9", None));
        assert!(!is_update(&release, "nightly", None));
    }

    #[test]
    fn windows_runs_its_own_setup() {
        let setup = Install::WindowsSetup;
        assert_eq!(
            chosen(&setup, "x86_64").as_deref(),
            Some("Sue-0.0.4-windows-x64-setup.exe")
        );
        assert_eq!(
            chosen(&setup, "x86").as_deref(),
            Some("Sue-0.0.4-windows-x86-setup.exe")
        );
        assert_eq!(
            chosen(&setup, "aarch64").as_deref(),
            Some("Sue-0.0.4-windows-arm64-setup.exe")
        );
        assert!(matches!(plan(&v004(), &setup, "x86_64"), Plan::Run(_)));
        assert_eq!(chosen(&Install::WindowsPortable, "x86_64"), None);
        assert_eq!(
            chosen(&Install::Scoop, "x86_64").as_deref(),
            Some("scoop update sue")
        );
    }

    #[test]
    fn macos_opens_the_disk_image() {
        for arch in ["x86_64", "aarch64"] {
            assert_eq!(
                chosen(&Install::MacApp, arch).as_deref(),
                Some("Sue-0.0.4-macos-universal.dmg")
            );
        }
    }

    #[test]
    fn linux_follows_how_sue_was_installed() {
        let appimage = Install::AppImage(PathBuf::from("/home/me/Sue.AppImage"));
        assert_eq!(
            plan(&v004(), &appimage, "x86_64"),
            Plan::AppImage {
                asset: v004()
                    .asset("Sue-0.0.4-linux-x86_64.AppImage")
                    .cloned()
                    .expect("asset"),
                path: PathBuf::from("/home/me/Sue.AppImage"),
            }
        );
        assert_eq!(
            chosen(&appimage, "aarch64").as_deref(),
            Some("Sue-0.0.4-linux-aarch64.AppImage")
        );
        // No AppImage for RISC-V: the page.
        assert_eq!(chosen(&appimage, "riscv64"), None);
        assert_eq!(
            chosen(&Install::Deb, "x86_64").as_deref(),
            Some("Sue-0.0.4-linux-amd64.deb")
        );
        assert_eq!(
            chosen(&Install::Deb, "aarch64").as_deref(),
            Some("Sue-0.0.4-linux-arm64.deb")
        );
        assert_eq!(
            chosen(&Install::Deb, "riscv64").as_deref(),
            Some("Sue-0.0.4-linux-riscv64.deb")
        );
        assert_eq!(
            chosen(&Install::Rpm, "x86_64").as_deref(),
            Some("Sue-0.0.4-linux-x86_64.rpm")
        );
        assert_eq!(
            chosen(&Install::Rpm, "riscv64").as_deref(),
            Some("Sue-0.0.4-linux-riscv64.rpm")
        );
        assert_eq!(
            chosen(&Install::Arch, "aarch64").as_deref(),
            Some("Sue-0.0.4-linux-aarch64.pkg.tar.zst")
        );
        assert_eq!(
            chosen(&Install::Flatpak, "x86_64").as_deref(),
            Some("Sue-0.0.4-linux-x86_64.flatpak")
        );
        match plan(&v004(), &Install::Deb, "x86_64") {
            Plan::Package { command, .. } => assert_eq!(command, "sudo apt install"),
            other => panic!("a package, not {other:?}"),
        }
        assert_eq!(chosen(&Install::LinuxFiles, "x86_64"), None);
        assert_eq!(chosen(&Install::Unpacked, "x86_64"), None);
    }

    #[test]
    fn phones_and_the_browser() {
        for arch in ["aarch64", "x86_64"] {
            assert_eq!(
                chosen(&Install::Android, arch).as_deref(),
                Some("Sue-0.0.4-android.apk")
            );
        }
        assert_eq!(chosen(&Install::Ios, "aarch64"), None);
        assert_eq!(plan(&v004(), &Install::Browser, "wasm32"), Plan::Current);
    }

    #[test]
    fn a_missing_file_opens_the_page() {
        let mut release = v004();
        release.assets.retain(|asset| !asset.name.ends_with(".exe"));
        assert_eq!(plan(&release, &Install::WindowsSetup, "x86_64"), Plan::Page);
        assert_eq!(plan(&release, &Install::WindowsSetup, "sparc"), Plan::Page);
    }

    #[test]
    fn reads_the_sums() {
        let sums = "\
0123456789abcdef0123456789abcdef0123456789abcdef0123456789ABCDEF  Sue-0.0.4-android.apk
fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210 *sue.json
short  PKGBUILD
";
        assert_eq!(
            sum_for(sums, "Sue-0.0.4-android.apk").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        assert!(sum_for(sums, "sue.json").is_some());
        assert_eq!(sum_for(sums, "PKGBUILD"), None);
        assert_eq!(sum_for(sums, "missing"), None);
    }

    #[test]
    fn names_installs() {
        assert_eq!(Install::from_name("Setup"), Some(Install::WindowsSetup));
        assert_eq!(Install::from_name("scoop"), Some(Install::Scoop));
        assert_eq!(Install::from_name("deb"), Some(Install::Deb));
        assert_eq!(Install::from_name("nonsense"), None);
        assert_eq!(
            package_command("sudo apt install", Path::new("/tmp/it's.deb")),
            "sudo apt install '/tmp/it'\\''s.deb'"
        );
    }

    /// Waits for a job's answer.
    #[cfg(not(target_arch = "wasm32"))]
    fn wait<T>(job: impl Fn() -> Option<T>) -> T {
        loop {
            if let Some(answer) = job() {
                return answer;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Downloads a real file by its link, as Data Transfers does. Needs the
    /// network: `cargo test -p sue-platform -- --ignored real_link`.
    #[test]
    #[ignore = "needs the network"]
    #[cfg(not(target_arch = "wasm32"))]
    fn real_link() {
        let dir = std::env::temp_dir().join(format!("sue-link-test-{}", std::process::id()));
        let seen = std::sync::Mutex::new(0.0f32);
        let file = download_link(
            "https://raw.githubusercontent.com/MagiGun/sue/main/LICENSE",
            &dir,
            "Sue/test",
            &|fraction| *seen.lock().unwrap() = fraction,
            &|| false,
        )
        .expect("the file");
        assert_eq!(file.file_name().unwrap(), "LICENSE");
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("MIT"), "{text}");
        assert!(!dir.join("LICENSE.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Asks GitHub for the real latest release and downloads its smallest
    /// listed file, checked against its sums. Needs the network:
    /// `cargo test -p sue-platform -- --ignored real_release`.
    #[test]
    #[ignore = "needs the network"]
    #[cfg(not(target_arch = "wasm32"))]
    fn real_release() {
        let job = check_latest("Sue/0.0.3");
        let release = wait(|| job.take()).expect("the latest release");
        assert!(is_newer(&release.tag, "0.0.3"), "{}", release.tag);
        assert!(release.asset(SUMS).is_some());
        for install in [
            Install::WindowsSetup,
            Install::MacApp,
            Install::Deb,
            Install::Android,
        ] {
            let chosen = plan(&release, &install, "x86_64");
            assert!(
                !matches!(chosen, Plan::Page),
                "{install:?} found no file in {}",
                release.tag
            );
        }
        let asset = release
            .assets
            .iter()
            .filter(|asset| asset.name != SUMS)
            .min_by_key(|asset| asset.size)
            .expect("a file")
            .clone();
        let dir = std::env::temp_dir().join(format!("sue-update-test-{}", std::process::id()));
        let download = download(&release, &asset, &dir, "Sue/0.0.3");
        let path = wait(|| download.take()).expect("a checked download");
        assert_eq!(
            std::fs::metadata(&path).map(|meta| meta.len()).ok(),
            Some(asset.size)
        );
        assert_eq!(download.progress().0, asset.size);
        // A file the sums do not list is refused.
        let mut stranger = asset.clone();
        stranger.name = "not-in-the-sums.txt".to_owned();
        let refused = download_named(&release, &stranger, &dir);
        assert!(refused.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn download_named(release: &Release, asset: &Asset, dir: &Path) -> Result<PathBuf, String> {
        let download = download(release, asset, dir, "Sue/0.0.3");
        wait(|| download.take())
    }
}
