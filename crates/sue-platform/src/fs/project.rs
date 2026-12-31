//! Content checks for shared files. The baseline describes bytes opened
//! or successfully written, independent of edits or later autosaves.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use sha2::{Digest, Sha256};

/// Exact file content, independent of filesystem time precision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    bytes: u64,
    digest: [u8; 32],
}

/// Only native desktop projects have a local path that stays authoritative.
#[must_use]
pub fn tracked(path: &Path) -> bool {
    let os = crate::OsFamily::current();
    os != crate::OsFamily::Web && !os.is_mobile() && !super::provider_project(path)
}

fn changed() -> io::Error {
    io::ErrorKind::AlreadyExists.into()
}

/// A picker choice binds to the open file, or to exclusive creation if
/// the name was free. Hashing a path reopened later would approve an
/// unrelated file renamed into place while the worker was busy.
pub struct Destination(Option<(File, fs::Metadata)>);

impl Destination {
    /// Capture only the handle and metadata when the chooser returns.
    /// Content reads belong on the save worker.
    ///
    /// # Errors
    /// Returns an error if the chosen location is not a regular file or
    /// cannot be opened. Only a missing name permits a new project: also
    /// one in a folder whose own name a file has taken, which some systems
    /// tell apart (writing it is what fails then).
    pub fn capture(path: &Path) -> io::Result<Self> {
        match fs::metadata(path) {
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(Self(None));
            }
            Err(err) => return Err(err),
            Ok(meta) if !meta.is_file() => return Err(changed()),
            Ok(_) => {}
        }
        let file = File::open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err(changed());
        }
        Ok(Self(Some((file, before))))
    }

    /// Fingerprint the selected file, even if the worker started late.
    ///
    /// # Errors
    /// Returns a conflict for a file changed since selection or a read error.
    pub fn fingerprint(
        self,
        path: &Path,
        check: impl Fn() -> io::Result<()>,
    ) -> io::Result<Option<Stamp>> {
        let Some((mut file, before)) = self.0 else {
            return Ok(None);
        };
        check()?;
        file.try_lock_shared().map_err(|_| changed())?;
        Stamp::read(path, &mut file, &before, &check).map(Some)
    }
}

impl Stamp {
    /// From the exact bytes loaded into memory. This needs no file access.
    #[must_use]
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self {
            bytes: bytes.len() as u64,
            digest: Sha256::digest(bytes).into(),
        }
    }

    /// Use the original project, before re-encoding or editing.
    #[must_use]
    pub fn opened(path: &Path, bytes: &[u8]) -> Option<Self> {
        tracked(path).then(|| Self::of_bytes(bytes))
    }

    /// A single line in the optional recovery metadata.
    #[must_use]
    pub fn note(self) -> String {
        use std::fmt::Write as _;
        let mut value = format!("{}:", self.bytes);
        for byte in self.digest {
            let _ = write!(value, "{byte:02x}");
        }
        value
    }

    /// Missing or damaged evidence can never authorize replacement.
    #[must_use]
    pub fn from_note(value: &str) -> Option<Self> {
        let (bytes, hex) = value.split_once(':')?;
        let mut digest = [0; 32];
        if hex.len() != digest.len() * 2 || !hex.is_ascii() {
            return None;
        }
        for (index, byte) in digest.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
        }
        Some(Self {
            bytes: bytes.parse().ok()?,
            digest,
        })
    }

    fn read(
        path: &Path,
        file: &mut File,
        before: &fs::Metadata,
        check: &impl Fn() -> io::Result<()>,
    ) -> io::Result<Self> {
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 128 * 1024];
        let mut left = before.len();
        while left != 0 {
            check()?;
            let n = left.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..n])?;
            hash.update(&buffer[..n]);
            left -= n as u64;
        }
        // An external writer may ignore locks, or replace the name during the read.
        let after = fs::metadata(path).map_err(|_| changed())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (before.dev(), before.ino()) != (after.dev(), after.ino()) {
                return Err(changed());
            }
        }
        if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
            return Err(changed());
        }
        Ok(Self {
            bytes: before.len(),
            digest: hash.finalize().into(),
        })
    }

    fn verify(self, path: &Path, check: &impl Fn() -> io::Result<()>) -> io::Result<File> {
        // Network filesystems may require write access for an exclusive lock.
        // Do not create or truncate the destination.
        let mut file =
            File::options()
                .read(true)
                .write(true)
                .open(path)
                .map_err(|err| match err.kind() {
                    io::ErrorKind::NotFound => changed(),
                    _ => err,
                })?;
        file.try_lock().map_err(|_| changed())?;
        let before = file.metadata()?;
        if !before.is_file()
            || before.len() != self.bytes
            || Self::read(path, &mut file, &before, check)? != self
        {
            return Err(changed());
        }
        Ok(file)
    }
}

// Hold the destination lock through publication. For a missing file the
// publication itself must be exclusive, even if another writer races us.
fn guarded(
    path: &Path,
    expected: Option<Stamp>,
    check: impl Fn() -> io::Result<()>,
    fill: impl FnOnce(&mut dyn super::SeekWriter) -> io::Result<()>,
) -> io::Result<()> {
    if expected.is_some() && !path.is_file() {
        return Err(changed());
    }
    let mut _lock = None;
    super::stage_seekable(
        path,
        fill,
        |_| {
            if let Some(stamp) = expected {
                _lock = Some(stamp.verify(path, &check)?);
            }
            check()
        },
        expected.is_none(),
    )
}

/// Conditionally replace application data such as an installed brush
/// profile. A missing baseline permits only exclusive creation.
///
/// # Errors
/// Returns AlreadyExists for conflicts, or an underlying file error.
pub fn write_if_unchanged(path: &Path, expected: Option<Stamp>, bytes: &[u8]) -> io::Result<()> {
    if cfg!(target_arch = "wasm32") {
        // The browser store runs synchronously on the page thread.
        let Some(stamp) = expected else {
            return super::write_new(path, bytes);
        };
        let current = super::read(path).map_err(|err| {
            if err.kind() == io::ErrorKind::NotFound {
                changed()
            } else {
                err
            }
        })?;
        if Stamp::of_bytes(&current) != stamp {
            return Err(changed());
        }
        return super::write_atomic(path, bytes);
    }
    guarded(path, expected, || Ok(()), |out| out.write_all(bytes))
}

/// [`write_if_unchanged`] for a file made piece by piece. `fill` runs
/// first, so a change made while it works counts too.
///
/// # Errors
/// Returns AlreadyExists for conflicts, the error of `fill`, or an
/// underlying file error.
pub fn write_seekable_if_unchanged(
    path: &Path,
    expected: Option<Stamp>,
    fill: impl FnOnce(&mut dyn super::SeekWriter) -> io::Result<()>,
) -> io::Result<()> {
    guarded(path, expected, || Ok(()), fill)
}

// Hash the bytes actually accepted by the writer, including partial writes.
struct Output<'a> {
    out: &'a mut dyn Write,
    hash: Sha256,
    bytes: u64,
}

impl Write for Output<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = self.out.write(bytes)?;
        self.hash.update(&bytes[..n]);
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

/// Save on a worker. A new destination has no expected stamp. After the
/// temporary file has been flushed, check an existing destination before
/// committing, and return the new baseline only on success.
///
/// # Errors
/// Returns the localized conflict error if the destination was replaced,
/// moved or locked, or propagates a cancellation or file error.
pub fn write(
    path: &Path,
    expected: Option<Stamp>,
    conflict: &str,
    check: impl Fn() -> io::Result<()>,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Option<Stamp>> {
    replace(path, expected, check, fill).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            io::Error::other(conflict.to_owned())
        } else {
            error
        }
    })
}

/// As [`write`], for a caller that knows what to do about a conflict: it
/// is [`io::ErrorKind::AlreadyExists`].
///
/// # Errors
/// See [`write`].
pub fn replace(
    path: &Path,
    expected: Option<Stamp>,
    check: impl Fn() -> io::Result<()>,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<Option<Stamp>> {
    if !tracked(path) {
        super::write_project_with(path, fill)?;
        return Ok(None);
    }
    let mut saved = None;
    guarded(path, expected, check, |out| {
        let mut output = Output {
            out,
            hash: Sha256::new(),
            bytes: 0,
        };
        fill(&mut output)?;
        saved = Some(Stamp {
            bytes: output.bytes,
            digest: output.hash.finalize().into(),
        });
        Ok(())
    })?;
    Ok(saved)
}

#[cfg(all(
    test,
    not(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))
))]
mod tests {
    use super::*;

    #[test]
    fn checks_the_full_destination_after_staging_even_when_the_size_matches() {
        let unique = crate::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        let dir = std::env::temp_dir().join(format!("sue-stamp-{}-{unique}", std::process::id()));
        let path = dir.join("project.SUE");
        let save = |stamp| {
            write(
                &path,
                stamp,
                "changed",
                || Ok(()),
                |out| out.write_all(b"before"),
            )
        };
        let initial = save(None).unwrap();
        assert!(initial.is_some());
        assert_eq!(initial, Stamp::opened(&path, b"before"));
        assert_eq!(save(initial).unwrap(), initial);

        let error = write(
            &path,
            initial,
            "changed",
            || Ok(()),
            |out| {
                out.write_all(b"ours")?;
                fs::write(&path, b"theirs")
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "changed");
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);

        let theirs = Stamp::opened(&path, b"theirs");
        let file = File::options().read(true).write(true).open(&path).unwrap();
        file.try_lock().unwrap();
        assert_eq!(save(theirs).unwrap_err().to_string(), "changed");
        drop(file);

        let cancelled = write(
            &path,
            theirs,
            "changed",
            || Err(io::ErrorKind::Interrupted.into()),
            |out| out.write_all(b"ours"),
        );
        assert_eq!(cancelled.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        assert_eq!(
            Destination::capture(&path)
                .unwrap()
                .fingerprint(&path, || Ok(()))
                .unwrap(),
            theirs
        );
        let stamp = theirs.unwrap();
        assert_eq!(Stamp::from_note(&stamp.note()), Some(stamp));
        assert!(Stamp::from_note("1:bad").is_none());
        let profile = dir.join("installed-brushes.suebrush");
        write_if_unchanged(&profile, None, b"theirs").unwrap();
        for expected in [None, initial] {
            assert_eq!(
                write_if_unchanged(&profile, expected, b"ours")
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::AlreadyExists
            );
            assert_eq!(fs::read(&profile).unwrap(), b"theirs");
        }
        write_if_unchanged(&profile, theirs, b"ours").unwrap();
        assert_eq!(fs::read(&profile).unwrap(), b"ours");
        let fresh = dir.join("fresh.sue");
        let err = write(
            &fresh,
            None,
            "changed",
            || Ok(()),
            |out| {
                out.write_all(b"ours")?;
                fs::write(&fresh, b"theirs")
            },
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "changed");
        assert_eq!(fs::read(&fresh).unwrap(), b"theirs");
        let _ = fs::remove_dir_all(dir);
    }
}
