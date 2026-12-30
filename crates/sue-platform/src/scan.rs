//! Pages from a scanner, for File, Import, Scan.
//!
//! - Windows: its own scan dialog (the audited `sue-windows` crate,
//!   module `scan`), so every scanner Windows knows works.
//! - Elsewhere there is no route yet ([`available`] is `false`).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// Why nothing was scanned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanError {
    /// Sue cannot scan on this system yet.
    Unsupported,
    /// No scanner is connected.
    NoScanner,
    /// It is off, asleep or out of reach.
    Offline,
    /// It is warming up, or another program uses it.
    Busy,
    /// No paper in the feeder.
    NoPaper,
    /// Anything else: what the system said.
    Failed(String),
}

/// What a scan gives: the pictures in their order, none if cancelled.
pub type Scanned = Result<Vec<PathBuf>, ScanError>;

/// Whether this system can scan.
#[must_use]
pub fn available() -> bool {
    cfg!(target_os = "windows") && !crate::is_agent_session()
}

/// A scan under way: the system's dialog is open.
#[derive(Debug)]
pub struct Scan {
    pages: Receiver<Scanned>,
}

impl Scan {
    /// Opens the scan dialog over Sue's window. The pictures go into
    /// `dir`, called `name`. `wake` is called from another thread when it
    /// ended, so the interface draws again. Call it on the window's
    /// thread.
    ///
    /// # Errors
    /// [`ScanError::Unsupported`] where there is no route, or
    /// [`ScanError::Failed`] if `dir` cannot be made.
    pub fn start(
        dir: PathBuf,
        name: String,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, ScanError> {
        if !available() {
            return Err(ScanError::Unsupported);
        }
        crate::fs::create_dir_all(&dir).map_err(|error| ScanError::Failed(error.to_string()))?;
        #[cfg(target_os = "windows")]
        {
            let owner = sue_windows::scan::window_in_front();
            Ok(Self::with(wake, move || {
                sue_windows::scan::scan(owner, &dir, &name).map_err(from_windows)
            }))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (name, wake);
            Err(ScanError::Unsupported)
        }
    }

    /// A scan that asks `pages` on a thread of its own, for tests.
    #[doc(hidden)]
    pub fn with(
        wake: Box<dyn Fn() + Send + Sync>,
        pages: impl FnOnce() -> Scanned + Send + 'static,
    ) -> Self {
        let (send, receive) = channel();
        // A thread that cannot start drops `send`: the scan has failed.
        let _ = std::thread::Builder::new()
            .name("sue-scan".to_owned())
            .spawn(move || {
                let _ = send.send(pages());
                wake();
            });
        Self { pages: receive }
    }

    /// What it gave, once it ended; `None` while the dialog is open.
    #[must_use]
    pub fn done(&self) -> Option<Scanned> {
        match self.pages.try_recv() {
            Ok(pages) => Some(pages),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(ScanError::Failed(String::new()))),
        }
    }
}

#[cfg(target_os = "windows")]
fn from_windows(error: sue_windows::scan::ScanError) -> ScanError {
    use sue_windows::scan::ScanError as Win;
    match error {
        Win::NoScanner => ScanError::NoScanner,
        Win::Offline => ScanError::Offline,
        Win::Busy => ScanError::Busy,
        Win::NoPaper => ScanError::NoPaper,
        Win::Failed(why) => ScanError::Failed(why),
    }
}
