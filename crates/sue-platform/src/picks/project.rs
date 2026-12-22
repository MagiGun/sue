//! Android project saves have a second destination beyond the local cache.
//! The save worker must hear the provider's answer before reporting success.

use std::io::Write;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::*;

const HEADER: &str = "# Sue picked project 1";
const RECENT: usize = 24;

fn project_name(name: &str) -> bool {
    let path = Path::new(name);
    path.file_name().is_some_and(|base| base == name)
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("sue"))
}

impl Staging {
    /// Read only small routing notes in our private project slots. Never
    /// put an earlier session's files on the automatic delivery list.
    pub(super) fn restore_projects(&mut self) {
        let Ok(entries) = fs::read_dir(self.root.join("projects")) else {
            return;
        };
        let mut slots: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let id = entry.file_name().to_str()?.parse::<u64>().ok()?;
                entry
                    .file_type()
                    .ok()?
                    .is_dir()
                    .then_some((id, entry.path()))
            })
            .collect();
        slots.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));
        for (_, dir) in slots {
            let note = dir.join(".document");
            if !fs::metadata(&note).is_ok_and(|meta| meta.len() <= 65536) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&note) else {
                continue;
            };
            let mut lines = text.lines();
            let (Some(HEADER), Some(name), Some(uri), None) =
                (lines.next(), lines.next(), lines.next(), lines.next())
            else {
                continue;
            };
            if !project_name(name) || file_name(name) != name || uri.is_empty() {
                continue;
            }
            let path = dir.join(name);
            if !path.is_file() || self.restored.len() >= RECENT {
                // Retire only our own cached file and routing note. Never
                // follow the URI or remove a folder with unknown contents.
                let _ = fs::remove_file(&path);
                let _ = fs::remove_file(&note);
                let _ = fs::remove_dir(dir);
                continue;
            }
            self.shown.insert(
                path.clone(),
                ShownPlace {
                    name: name.to_owned(),
                    folder: document_folder(uri),
                },
            );
            self.restored.insert(path, uri.to_owned());
        }
    }
}

impl<S: System> Picker<S> {
    pub(super) fn document_slot(&mut self, name: &str, uri: &str) -> io::Result<PathBuf> {
        if !S::WRITES_BACK || !project_name(name) {
            return self.staging.slot(name);
        }
        let name = file_name(name);
        let parent = self.staging.root.join("projects");
        fs::create_dir_all(&parent)?;
        loop {
            self.staging.next += 1;
            let dir = parent.join(self.staging.next.to_string());
            match fs::create_dir(&dir) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                result => result?,
            }
            let note = format!("{HEADER}\n{name}\n{uri}\n");
            crate::write_atomic(&dir.join(".document"), note.as_bytes())?;
            return Ok(dir.join(name));
        }
    }

    pub(crate) fn stages(&self, path: &Path) -> bool {
        path.starts_with(&self.staging.root)
    }

    pub(super) fn refreshing(&self) -> bool {
        self.staging
            .away
            .iter()
            .any(|file| self.staging.restored.contains_key(file))
    }

    /// Re-read the provider's current bytes on a worker. A revoked grant,
    /// lost connection or interrupted refresh leaves the local copy intact.
    pub(crate) fn refresh_project(&mut self, path: &Path) -> Option<Picking> {
        let Some(place) = self.staging.restored.get(path).cloned() else {
            return (path.starts_with(self.staging.root.join("projects"))
                && !self.staging.shown.contains_key(path))
            .then(|| Picking::Failed("Open the document again with File > Open.".to_owned()));
        };
        if self.asking.is_some() || self.flights > 0 || self.staging.publishing.contains(&place) {
            return Some(Picking::Failed(
                "another file is still opening or saving".to_owned(),
            ));
        }
        let shown = self.staging.shown(path)?;
        self.staging.away.insert(path.to_path_buf());
        self.spawn(
            move |system, file| {
                let fresh = file.with_file_name(".refresh");
                let result = system
                    .copy_in(&place, &fresh)
                    .and_then(|()| fs::rename(&fresh, &file).map_err(|error| error.to_string()))
                    .map_err(|why| {
                        let _ = fs::remove_file(&fresh);
                        format!("Open the document again with File > Open. {why}")
                    });
                Landed::Opened {
                    file,
                    place,
                    shown,
                    result,
                }
            },
            path.to_path_buf(),
        );
        Some(Picking::Waiting)
    }
}

/// Reserve both the slot and the provider document. Even after a timeout,
/// another save must not race a provider that is still writing.
struct Delivery<S: System> {
    picker: Arc<Mutex<Picker<S>>>,
    file: PathBuf,
    uri: String,
    confirmed: bool,
}

impl<S: System> Drop for Delivery<S> {
    fn drop(&mut self) {
        let mut picker = self.picker.lock().unwrap_or_else(PoisonError::into_inner);
        picker.staging.publishing.remove(&self.uri);
        picker.staging.away.remove(&self.file);
        if self.confirmed
            && let Some(now) = stamp(&self.file)
        {
            picker.staging.stamps.insert(self.file.clone(), now);
        }
    }
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn save<S: System>(
    picker: &Arc<Mutex<Picker<S>>>,
    file: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    save_with_timeout(picker, file, fill, Duration::from_secs(60), false)
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn save_new<S: System>(
    picker: &Arc<Mutex<Picker<S>>>,
    file: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> io::Result<()> {
    save_with_timeout(picker, file, fill, Duration::from_secs(60), true)
}

pub(super) fn save_with_timeout<S: System>(
    picker: &Arc<Mutex<Picker<S>>>,
    file: &Path,
    fill: impl FnOnce(&mut dyn Write) -> io::Result<()>,
    timeout: Duration,
    new_only: bool,
) -> io::Result<()> {
    let mut state = picker.lock().unwrap_or_else(PoisonError::into_inner);
    if !state.stages(file) {
        drop(state);
        return if new_only {
            crate::fs::write_new_then(file, fill, |_| Ok(()))
        } else {
            crate::write_atomic_with(file, fill)
        };
    }
    let uri = state
        .staging
        .document(file)
        .cloned()
        .ok_or_else(|| io::Error::other("the document is no longer connected. Use Save As."))?;
    if state.staging.away.contains(file) || !state.staging.publishing.insert(uri.clone()) {
        return Err(io::Error::other("the document is still being written"));
    }
    state.staging.away.insert(file.to_path_buf());
    let system = Arc::clone(&state.system);
    drop(state);
    let mut delivery = Some(Delivery {
        picker: Arc::clone(picker),
        file: file.to_path_buf(),
        uri,
        confirmed: false,
    });
    let deliver = |candidate: &Path| -> io::Result<()> {
        let guard = delivery.take().expect("one handover per project");
        let (send, receive) = channel();
        let candidate = candidate.to_path_buf();
        std::thread::Builder::new()
            .name("sue-provider".to_owned())
            .spawn(move || {
                let result = system
                    .copy_out(&candidate, &guard.uri)
                    .map_err(io::Error::other);
                let _ = send.send((guard, result));
            })?;
        let (guard, result) = receive.recv_timeout(timeout).map_err(|error| match error {
            std::sync::mpsc::RecvTimeoutError::Timeout => io::Error::new(
                io::ErrorKind::TimedOut,
                "the provider has not confirmed the write. Check the document and use Save As.",
            ),
            std::sync::mpsc::RecvTimeoutError::Disconnected => {
                io::Error::other("the provider stopped")
            }
        })?;
        // Hold the slot through the rename and stamp it exactly once.
        delivery = Some(guard);
        result
    };
    let result = if new_only {
        crate::fs::write_new_then(file, fill, deliver)
    } else {
        crate::fs::write_atomic_then(file, fill, deliver)
    };
    if let Some(guard) = &mut delivery {
        guard.confirmed = result.is_ok();
    }
    result
}
