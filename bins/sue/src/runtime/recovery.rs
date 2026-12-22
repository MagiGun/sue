//! Manual project recovery. Capturing holds a read-only reference to the
//! open file and a shared snapshot. Opening a point only creates a new file.
//! Neither operation goes through the project or applet save callbacks.

use super::{
    FilePick, Instant, PICK_POLL, Path, PathBuf, Running, Runtime, ShellRequest, TransferKind,
    file_name, save,
};
use std::sync::Arc;
use sue_core::{EntityId, JobContext, pixels::PixelOptions};
use sue_wm::{RecoveryPoint, RecoveryPoints};

pub(super) const PICK: &str = "copy-recovery-point/";

pub(super) enum Finished {
    Created(String, Option<String>),
    Copied(PathBuf),
}

impl Runtime {
    fn recovery_error(&mut self, error: &str) {
        self.shell.notify_with(
            tr!("recovery-failed", error = error),
            sue_lang::text("wm", "recovery-points"),
            ShellRequest::RecoveryPoints,
        );
    }

    fn point_store(&mut self) -> Option<RecoveryPoints> {
        // A running project save temporarily owns project_file. Taking a
        // point from its empty placeholder would lose unknown chunks.
        if self.saving.is_some() || self.keeping.is_some() || self.recovery_job.is_some() {
            self.recovery_error(&tr!("recovery-busy"));
            return None;
        }
        let store = self.work.recovery_points();
        if store.is_none() {
            self.recovery_error(&sue_lang::text("wm", "recovery-unavailable"));
        }
        store
    }

    fn run_recovery(
        &mut self,
        label: &str,
        path: Option<PathBuf>,
        task: impl FnOnce(&JobContext) -> Result<Finished, String> + Send + 'static,
    ) {
        self.recovery_job = Some(Running::spawn(
            &mut self.transfers,
            TransferKind::Export,
            label,
            path,
            self.engine.world.arena.revision(),
            move |job| {
                let outcome = task(job);
                let result = outcome.as_ref().map(|_| ()).map_err(Clone::clone);
                (outcome, result)
            },
        ));
        self.next_transfer_poll = Some(Instant::now());
        self.shell.touch();
    }

    pub(super) fn create_point(&mut self, name: &str) {
        if !RecoveryPoint::valid_name(name) {
            self.recovery_error(&sue_lang::text("wm", "recovery-name-length"));
            return;
        }
        let Some(store) = self.point_store() else {
            return;
        };
        let anchor = self.first_page(None).map(|(id, _)| id).or_else(|| {
            self.engine
                .world
                .arena
                .iter()
                .next()
                .map(|(_, entity)| entity.id())
        });
        let Some(anchor) = anchor else {
            self.recovery_error(&tr!("recovery-empty"));
            return;
        };
        if self.applets.holds_preview() {
            self.recovery_error(&tr!("recovery-preview"));
            return;
        }
        let (title, _) = self.what_is_open();
        let title = if title.is_empty() {
            sue_lang::text("wm", "untitled")
        } else {
            title
        };
        let name = name.trim().to_owned();
        let label = tr!("recovery-transfer", name = name.as_str());
        let project = self.project.clone();
        let file = Arc::clone(&self.project_file);
        let snapshot = self.engine.world.arena.clone();
        self.run_recovery(&label, None, move |job| {
            let mut file = Arc::unwrap_or_clone(file);
            save::fill(&mut file, &snapshot, &PixelOptions::SAVE, Some(job));
            drop(snapshot);
            if job.is_cancelled() {
                return Err(tr!("recovery-stopped"));
            }
            let point = store
                .create(&name, project.as_deref(), (anchor, &title), &file)
                .map_err(|error| error.to_string())?;
            drop(file);
            let warning = store.rotate(&point).err().map(|e| e.to_string());
            job.set_progress(1.0);
            Ok(Finished::Created(name, warning))
        });
    }

    pub(super) fn pick_point_copy(&mut self, id: EntityId) {
        self.engine.requests.push(ShellRequest::PickFile(
            FilePick::save(
                None,
                &format!("{PICK}{id}"),
                &tr!("recovery-copy-title"),
                &tr!("recovery-copy-file"),
            )
            .types(vec![sue_wm::FileType::new(&tr!("sue-project"), &["sue"])]),
        ));
    }

    pub(super) fn copy_point(&mut self, value: &str, path: &Path) {
        let Some(store) = self.point_store() else {
            return;
        };
        let Ok(id) = value.parse() else {
            self.recovery_error(&tr!("recovery-invalid"));
            return;
        };
        let destination = match path.extension() {
            Some(ext) if ext.eq_ignore_ascii_case("sue") => path.to_path_buf(),
            None if sue_platform::shown_place(path).is_none() => path.with_extension("sue"),
            _ => {
                self.recovery_error(&tr!("recovery-extension"));
                return;
            }
        };
        // Exclusive creation in copy_to still protects against a path
        // being taken between this friendly check and the write.
        if sue_platform::fs::exists(&destination) || self.project.as_ref() == Some(&destination) {
            self.recovery_error(&tr!("recovery-existing"));
            return;
        }
        let label = file_name(&destination);
        self.run_recovery(&label, Some(destination.clone()), move |job| {
            job.set_progress(0.1);
            store.copy_to(id, &destination)?;
            job.set_progress(1.0);
            Ok(Finished::Copied(destination))
        });
    }

    pub(super) fn finish_recovery(&mut self) -> bool {
        let Some(running) = &self.recovery_job else {
            return false;
        };
        let finished = running.take();
        if finished.is_none() && !running.lost(&self.transfers) {
            return false;
        }
        self.recovery_job = None;
        match finished {
            Some(Ok(Finished::Created(name, warning))) => {
                self.shell.refresh_recovery(&self.work);
                if let Some(error) = warning {
                    self.shell
                        .notify(tr!("recovery-partial", name = name, error = error), true);
                } else {
                    self.shell
                        .notify(tr!("recovery-created", name = name), false);
                }
            }
            Some(Ok(Finished::Copied(path))) => {
                self.remember(&path, true, None);
                self.shell.notify_saved(&path, "");
            }
            Some(Err(error)) => self.recovery_error(&error),
            None => self.recovery_error(&tr!("recovery-stopped")),
        }
        sue_platform::deliver_picked_files();
        if sue_platform::picks_busy() {
            self.next_pick_poll
                .get_or_insert(Instant::now() + PICK_POLL);
        }
        true
    }
}
