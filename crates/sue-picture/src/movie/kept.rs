//! The file a decoder reads a movie from. The movie itself lives in the
//! project ([`sue_model::Encoded`]) and the system's decoders
//! want a path, so its bytes are written to Sue's cache when a decoder
//! first needs them, on the decoder's own thread. The file goes when the
//! last user of it goes, and what a crash left behind goes the next time
//! a movie is opened.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, PoisonError, Weak};

use sue_core::Shared;
use sue_model::Encoded;

/// One movie's bytes and the file they are written to.
#[derive(Debug)]
pub struct Kept {
    // Watched, never held: closing the project frees the movie.
    bytes: Weak<Vec<u8>>,
    path: PathBuf,
    writing: Mutex<()>,
}

/// The same file.
impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

impl Kept {
    /// The file for `movie`: the one its other decoders read, else a new
    /// one, not written yet.
    #[must_use]
    pub fn of(movie: &Encoded) -> Arc<Self> {
        static FILES: Mutex<Vec<Weak<Kept>>> = Mutex::new(Vec::new());
        let mut files = FILES.lock().unwrap_or_else(PoisonError::into_inner);
        files.retain(|file| file.strong_count() > 0);
        if let Some(found) = files
            .iter()
            .filter_map(Weak::upgrade)
            .find(|file| file.reads(movie))
        {
            return found;
        }
        let folder = folder();
        static LEFT_BEHIND: Once = Once::new();
        LEFT_BEHIND.call_once(|| clean(&folder));
        let extension: String = movie
            .format
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(8)
            .collect();
        let kept = Arc::new(Self {
            bytes: movie.bytes.watch(),
            path: folder.join(format!(
                "{}-{}.{extension}",
                std::process::id(),
                sue_core::EntityId::new()
            )),
            writing: Mutex::new(()),
        });
        files.push(Arc::downgrade(&kept));
        kept
    }

    /// Where it is.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `true` when it is the file of `movie`.
    #[must_use]
    pub fn reads(&self, movie: &Encoded) -> bool {
        Weak::ptr_eq(&self.bytes, &movie.bytes.watch())
    }

    /// `true` when nothing holds the movie any more.
    #[must_use]
    pub fn gone(&self) -> bool {
        self.bytes.strong_count() == 0
    }

    /// Writes the file unless it is there already.
    ///
    /// # Errors
    /// If the movie is gone or the disk refuses.
    pub fn write(&self) -> Result<(), String> {
        let _one = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(bytes) = Shared::revive(&self.bytes) else {
            return Err("the movie is gone".to_owned());
        };
        if sue_platform::fs::metadata(&self.path)
            .is_ok_and(|found| found.is_file() && found.len() == bytes.len() as u64)
        {
            return Ok(());
        }
        let write = || {
            if let Some(folder) = self.path.parent() {
                sue_platform::fs::create_dir_all(folder)?;
            }
            sue_platform::fs::write(&self.path, bytes.as_slice())
        };
        write().map_err(|error| error.to_string())
    }

    /// Takes the file away.
    pub fn remove(&self) {
        let _ = sue_platform::fs::remove_file(&self.path);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.remove();
    }
}

fn folder() -> PathBuf {
    let cache = if cfg!(test) {
        None
    } else {
        sue_platform::PlatformPaths::detect()
            .ok()
            .map(|paths| paths.cache_dir)
    };
    cache
        .unwrap_or_else(|| std::env::temp_dir().join("sue"))
        .join("movies")
}

/// Removes what other runs left. A file another Sue reads now stays (the
/// system refuses to remove it), and so does a fresh one, which that Sue
/// may be about to read. Taken from it later, it writes the file again.
fn clean(folder: &Path) {
    let hour = std::time::Duration::from_secs(3600);
    let Ok(files) = sue_platform::fs::list_dir(folder, false) else {
        return;
    };
    for file in files {
        let old = file
            .modified
            .is_some_and(|at| sue_platform::time::system_elapsed(at) > hour);
        if old && !file.is_dir {
            let _ = sue_platform::fs::remove_file(&file.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_movie_is_written_once_and_its_file_goes_with_it() {
        let movie = Encoded::new("mp4", vec![7; 300]);
        let copy = movie.clone();
        let kept = Kept::of(&movie);
        assert!(Arc::ptr_eq(&kept, &Kept::of(&copy)));
        assert!(!kept.path().exists());
        kept.write().unwrap();
        assert_eq!(std::fs::read(kept.path()).unwrap(), vec![7; 300]);
        // Another Sue may have cleaned the cache meanwhile.
        kept.remove();
        kept.write().unwrap();
        let path = kept.path().to_path_buf();
        assert!(path.exists() && !kept.gone());
        drop((movie, copy));
        assert!(kept.gone());
        drop(kept);
        assert!(!path.exists());
    }
}
