//! Bind a conversion review to its destination before encoding. An
//! existing file must still match after the output has been staged.
//! Never approve a new baseline when the user clicks Replace.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use sue_core::{JobHandle, JobPool};
use sue_platform::fs::{
    self, Metadata,
    project::{self, Destination, Stamp},
};
use sue_wm::Theme;
use sue_wm::ui::Dialog;

/// Keep a short local file operation immediate. Larger native reads
/// stream on a worker, without retaining a second document in memory.
const INLINE: u64 = 1024 * 1024;

fn workers() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new(1))
}

#[derive(Debug)]
struct Checking(JobHandle<io::Result<Stamp>>);

impl Drop for Checking {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Debug)]
enum State {
    Checking(Checking),
    Ready(Option<Stamp>),
    // Once confirmed, finish the write even if the review is dismissed.
    Writing(usize, JobHandle<io::Result<()>>),
    Done,
}

#[derive(Debug)]
pub(super) struct Guard {
    path: PathBuf,
    previous: Option<Metadata>,
    state: State,
}

#[derive(Debug)]
pub(super) enum Step {
    /// Keep the review until the next frame.
    Pending,
    /// The baseline is ready. Only now may replacement be offered.
    Ready,
    /// A content check was cancelled.
    Cancel,
    /// The write finished, or inspection failed before writing.
    Finished(usize, io::Result<()>),
}

fn conflict(error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::AlreadyExists {
        io::Error::new(error.kind(), tr!("clip-review-file-changed"))
    } else {
        error
    }
}

fn check_file(
    file: Destination,
    path: &Path,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<Stamp> {
    file.fingerprint(path, check)?
        .ok_or_else(|| io::ErrorKind::AlreadyExists.into())
}

fn publish(
    path: &Path,
    previous: Option<Metadata>,
    stamp: Option<Stamp>,
    bytes: &[u8],
) -> io::Result<()> {
    match (previous, stamp) {
        (None, None) => fs::write_new(path, bytes),
        // Keep the early metadata check too. It avoids staging a large
        // output when a file was moved, resized or touched during review.
        (Some(before), Some(expected)) if fs::metadata(path).is_ok_and(|now| now == before) => {
            project::write_if_unchanged(path, Some(expected), bytes)
        }
        _ => Err(io::ErrorKind::AlreadyExists.into()),
    }
}

fn take<T>(job: &mut JobHandle<io::Result<T>>) -> Option<io::Result<T>> {
    job.try_take().map(|result| {
        result
            .unwrap_or_else(|_| Err(io::Error::other(tr!("file-copy-worker-failed"))))
            .map_err(conflict)
    })
}

impl Guard {
    /// A sibling or automatic export may never replace another file.
    pub(super) fn new_only(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            previous: None,
            state: State::Ready(None),
        }
    }

    /// Capture the handle now so a deferred read cannot silently follow
    /// another file renamed over the one the user picked.
    pub(super) fn capture(path: &Path) -> io::Result<Self> {
        let meta = match fs::metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Err(io::Error::other(tr!("psd-not-file"))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Self::new_only(path));
            }
            Err(error) => return Err(error),
        };
        let state = if cfg!(target_arch = "wasm32") {
            // The browser file store lives on the page thread.
            State::Ready(Some(Stamp::of_bytes(&fs::read(path)?)))
        } else {
            let file = Destination::capture(path).map_err(conflict)?;
            if meta.len() > INLINE {
                let path = path.to_owned();
                State::Checking(Checking(workers().spawn("check destination", move |job| {
                    Ok(check_file(file, &path, || {
                        if job.is_cancelled() {
                            Err(io::ErrorKind::Interrupted.into())
                        } else {
                            Ok(())
                        }
                    }))
                })))
            } else {
                State::Ready(Some(check_file(file, path, || Ok(())).map_err(conflict)?))
            }
        };
        Ok(Self {
            path: path.to_owned(),
            previous: Some(meta),
            state,
        })
    }

    /// An open canvas already has an author-approved version. Checking a
    /// new baseline now would authorize changes made since it was read.
    pub(super) fn observed(path: &Path, stamp: Stamp) -> io::Result<Self> {
        let meta = match fs::metadata(path) {
            Ok(meta) if meta.is_file() => meta,
            Ok(_) => return Err(io::Error::other(tr!("psd-not-file"))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // Save may recreate a removed file, but only with an
                // exclusive create. A later writer always wins that race.
                return Ok(Self::new_only(path));
            }
            Err(error) => return Err(error),
        };
        Ok(Self {
            path: path.to_owned(),
            previous: Some(meta),
            state: State::Ready(Some(stamp)),
        })
    }
    pub(super) fn exists(&self) -> bool {
        self.previous.is_some()
    }

    pub(super) fn ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    pub(super) fn writing(&self) -> bool {
        matches!(self.state, State::Writing(..))
    }

    /// Move the encoded bytes to the worker when either file is large.
    /// A call consumes the approval, even on error.
    pub(super) fn write(&mut self, bytes: Vec<u8>) -> Step {
        let length = bytes.len();
        let State::Ready(stamp) = self.state else {
            return Step::Finished(length, Err(conflict(io::ErrorKind::AlreadyExists.into())));
        };
        let previous = self.previous;
        if !cfg!(target_arch = "wasm32")
            && previous.is_some_and(|meta| meta.len().max(length as u64) > INLINE)
        {
            let path = self.path.clone();
            let job = workers().spawn("replace destination", move |_| {
                Ok(publish(&path, previous, stamp, &bytes))
            });
            self.state = State::Writing(length, job);
            Step::Pending
        } else {
            self.state = State::Done;
            Step::Finished(
                length,
                publish(&self.path, previous, stamp, &bytes).map_err(conflict),
            )
        }
    }

    fn advance(&mut self) -> Step {
        match &mut self.state {
            State::Ready(_) => Step::Ready,
            State::Done => Step::Cancel,
            State::Checking(job) => match take(&mut job.0) {
                None => Step::Pending,
                Some(Ok(stamp)) => {
                    self.state = State::Ready(Some(stamp));
                    Step::Ready
                }
                Some(Err(error)) => {
                    self.state = State::Done;
                    Step::Finished(0, Err(error))
                }
            },
            State::Writing(length, job) => {
                let Some(result) = take(job) else {
                    return Step::Pending;
                };
                let length = *length;
                self.state = State::Done;
                Step::Finished(length, result)
            }
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context, theme: &Theme) -> Step {
        let next = self.advance();
        if !matches!(next, Step::Pending) {
            return next;
        }
        let writing = self.writing();
        let title = if writing {
            tr!("file-copy-writing")
        } else {
            tr!("file-copy-checking")
        };
        let dialog = Dialog::new("sue-paint-copy-progress", &title, theme).width(420.);
        let dialog = if writing {
            dialog.no_close_button()
        } else {
            dialog.cancel()
        };
        let answer = dialog
            .show(ctx, |ui| {
                ui.add(egui::Label::new(self.path.display().to_string()).wrap());
            })
            .answer;
        if !writing && answer.is_some() {
            self.state = State::Done;
            return Step::Cancel;
        }
        ctx.request_repaint_after(Duration::from_millis(40));
        Step::Pending
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    fn path(name: &str) -> PathBuf {
        let unique = sue_platform::time::system_now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("sue-{}-{unique}-{name}", std::process::id()))
    }

    fn assert_conflict(step: Step) {
        let Step::Finished(_, Err(error)) = step else {
            panic!("expected conflict")
        };
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(error.to_string(), tr!("clip-review-file-changed"));
    }

    fn wait(guard: &mut Guard) -> Step {
        for _ in 0..10_000 {
            let next = guard.advance();
            if !matches!(next, Step::Pending) {
                return next;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("file operation did not finish")
    }

    #[test]
    fn a_change_before_the_save_dialog_is_not_a_new_baseline() {
        let file = path("scene.clip");
        fs::write_new(&file, b"before").unwrap();
        let seen = Stamp::of_bytes(&fs::read(&file).unwrap());
        fs::write_atomic(&file, b"theirs").unwrap();
        let mut guard = Guard::observed(&file, seen).unwrap();
        assert_conflict(guard.write(b"ours".to_vec()));
        assert_eq!(fs::read(&file).unwrap(), b"theirs");
        let accepted = Stamp::of_bytes(&fs::read(&file).unwrap());
        let mut guard = Guard::observed(&file, accepted).unwrap();
        assert!(matches!(
            guard.write(b"new".to_vec()),
            Step::Finished(3, Ok(()))
        ));
        assert_eq!(fs::read(&file).unwrap(), b"new");
        std::fs::remove_file(&file).unwrap();
        let mut guard = Guard::observed(&file, accepted).unwrap();
        assert!(!guard.exists());
        fs::write_new(&file, b"returned").unwrap();
        assert_conflict(guard.write(b"ours".to_vec()));
        assert_eq!(fs::read(&file).unwrap(), b"returned");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn same_size_and_modified_time_do_not_authorize_a_different_file() {
        let file = path("equal.psd");
        fs::write_new(&file, b"before").unwrap();
        let mut guard = Guard::capture(&file).unwrap();
        assert!(guard.ready() && guard.exists());
        let before = fs::metadata(&file).unwrap();
        fs::write_atomic(&file, b"theirs").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(before.modified().unwrap())
            .unwrap();
        assert_eq!(fs::metadata(&file).unwrap(), before);
        assert_conflict(guard.write(b"ours".to_vec()));
        assert_eq!(fs::read(&file).unwrap(), b"theirs");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn cancel_preserves_the_original_and_a_confirmed_write_is_one_use() {
        let file = path("confirmed.psd");
        fs::write_new(&file, b"old").unwrap();
        drop(Guard::capture(&file).unwrap());
        assert_eq!(fs::read(&file).unwrap(), b"old");
        let mut guard = Guard::capture(&file).unwrap();
        assert!(matches!(
            guard.write(b"new".to_vec()),
            Step::Finished(3, Ok(()))
        ));
        assert_conflict(guard.write(b"again".to_vec()));
        assert_eq!(fs::read(&file).unwrap(), b"new");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_new_name_and_a_sibling_are_both_exclusive() {
        let file = path("copy.clip");
        let mut reviewed = Guard::capture(&file).unwrap();
        let mut sibling = Guard::new_only(&file);
        assert!(!reviewed.exists());
        fs::write_new(&file, b"other").unwrap();
        assert_conflict(reviewed.write(b"ours".to_vec()));
        assert_conflict(sibling.write(b"ours".to_vec()));
        assert_eq!(fs::read(&file).unwrap(), b"other");
        let mut existing = Guard::capture(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_conflict(existing.write(b"ours".to_vec()));
        assert!(!file.exists());
    }

    #[test]
    fn a_large_destination_is_checked_then_written_on_the_worker() {
        let file = path("large.psb");
        fs::write_new(&file, &vec![7; INLINE as usize + 1]).unwrap();
        let mut guard = Guard::capture(&file).unwrap();
        assert!(guard.exists() && !guard.ready() && !guard.writing());
        assert!(matches!(wait(&mut guard), Step::Ready));
        assert!(matches!(guard.write(b"reviewed".to_vec()), Step::Pending));
        assert!(guard.writing());
        assert!(matches!(wait(&mut guard), Step::Finished(8, Ok(()))));
        assert_eq!(fs::read(&file).unwrap(), b"reviewed");
        let mut guard = Guard::capture(&file).unwrap();
        fs::write_atomic(&file, b"other").unwrap();
        assert!(matches!(
            guard.write(vec![3; INLINE as usize + 1]),
            Step::Pending
        ));
        assert_conflict(wait(&mut guard));
        assert_eq!(fs::read(&file).unwrap(), b"other");
        std::fs::remove_file(file).unwrap();
    }
}
