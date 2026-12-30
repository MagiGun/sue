//! Saving the person's things to a folder ([`sue_wm::keepsakes`]): what
//! the step in the update window ([`crate::keep`]) asks for. Gathering
//! only lists what there is; a job makes the files and writes them.

use super::{
    Autosave, FilePick, Instant, PathBuf, Running, Runtime, ShellIo, ShellRequest, TextureUpload,
    TransferKind, save,
};
use std::sync::Arc;
use sue_core::{JobContext, SUE_VERSION, pixels::PixelOptions};
use sue_wm::TransferState;
use sue_wm::keepsakes::{Keepsake, KeepsakeSource, Parcel, Saved, Work, WorkSource};

use crate::keep::Stage;

/// The purpose of the dialog that asks for the folder.
pub(super) const PICK: &str = "keep-things";

impl Runtime {
    /// Offers to save the person's things, before an update (`updating`)
    /// or because they asked. With nothing of their own the update goes
    /// on by itself.
    pub(super) fn offer_to_keep(
        &mut self,
        updating: bool,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        if self.keep_job.is_some() {
            return;
        }
        let groups = self.gather(textures, now).groups();
        if groups.is_empty() {
            if updating {
                self.updater.go_on();
            } else {
                self.shell.notify(tr!("keep-nothing"), false);
            }
            return;
        }
        let paths = &self.engine.paths;
        let (documents, downloads) = if self.interactive {
            (paths.documents_dir(), paths.downloads_dir())
        } else {
            // A scripted run stays in the home folder it was given and
            // never writes into the person's real ones.
            let own = |name: &str| Some(paths.home_dir.join(name)).filter(|path| path.is_dir());
            (own("Documents"), own("Downloads"))
        };
        self.updater
            .ask_to_keep(updating, groups, documents, downloads);
        self.shell.touch();
    }

    /// Everything that goes into the folder: the projects Sue remembers,
    /// the work nobody saved, what the studios keep, and the settings.
    fn gather(&mut self, textures: &mut dyn TextureUpload, now: Instant) -> Parcel {
        self.settle_applets();
        self.typing.flush(&mut self.engine.history);
        let mut parcel = {
            let mut io = shell_io!(self, textures);
            self.shell.keepsakes(&mut io, now)
        };
        let mut projects: Vec<PathBuf> = self
            .work
            .projects()
            .into_iter()
            .map(|file| file.path.clone())
            .collect();
        if let Some(open) = &self.project
            && !projects.contains(open)
        {
            projects.push(open.clone());
        }
        // One deleted or moved since is not here to save.
        for path in projects
            .into_iter()
            .filter(|path| sue_platform::fs::exists(path))
        {
            parcel.work.push(Work {
                name: file_title(&path),
                unsaved: false,
                source: WorkSource::File(path),
            });
        }
        if self.has_unsaved() {
            let (title, _) = self.what_is_open();
            let name = self.project.as_deref().map_or(title, file_title);
            let file = Arc::clone(&self.project_file);
            let snapshot = self.engine.world.arena.clone();
            parcel.work.push(Work {
                name,
                unsaved: true,
                source: WorkSource::Open(Box::new(move |job| {
                    let mut file = Arc::unwrap_or_clone(file);
                    save::fill(&mut file, &snapshot, &PixelOptions::SAVE, Some(job));
                    file
                })),
            });
        }
        let kept: Vec<Autosave> = self.work.unsaved().cloned().collect();
        for kept in kept {
            parcel.work.push(Work {
                name: kept.title(),
                unsaved: true,
                source: WorkSource::Kept(kept),
            });
        }
        parcel.keepsakes.push(Keepsake {
            group: tr!("keep-settings"),
            back: tr!("keep-settings-back"),
            name: tr!("keep-settings-file"),
            count: 0,
            source: KeepsakeSource::Bytes(self.engine.world.rice.to_suerice().into_bytes()),
        });
        parcel
    }

    /// `true` when the open work was changed since it was last saved.
    fn has_unsaved(&self) -> bool {
        let arena = &self.engine.world.arena;
        !arena.is_empty() && self.saved_at != Some(arena.revision())
    }

    /// Asks the system for the folder the copy goes into.
    pub(super) fn pick_keep_folder(&mut self) {
        self.engine.requests.push(ShellRequest::PickFile(
            FilePick::open(None, PICK, &tr!("keep-pick-title")).folder(),
        ));
    }

    /// Writes everything into a new folder in `parent`, on a job.
    pub(super) fn keep_in(
        &mut self,
        parent: PathBuf,
        textures: &mut dyn TextureUpload,
        now: Instant,
    ) {
        if self.keep_job.is_some() {
            return;
        }
        // A shape shown while it is dragged is not the work yet.
        if self.applets.holds_preview() {
            self.updater
                .keep_stage(Stage::Failed(tr!("recovery-preview")));
            return;
        }
        // A running save has the project's file; its copy here would miss
        // what this version does not know.
        self.wait_jobs();
        let parcel = self.gather(textures, now);
        let name = tr!("keep-folder", version = SUE_VERSION);
        self.keep_job = Some(Running::spawn(
            &mut self.transfers,
            TransferKind::Export,
            &tr!("keep-saving"),
            Some(parent.join(&name)),
            self.engine.world.arena.revision(),
            move |job: &JobContext| {
                let saved = parcel.save(&parent, &name, job);
                let result = saved.as_ref().map(|_| ()).map_err(Clone::clone);
                (saved, result)
            },
        ));
        self.updater.keep_stage(Stage::Saving(0.0));
        self.next_transfer_poll = Some(now);
    }

    /// Stops the copy that is being written; the job takes its folder
    /// away again.
    pub(super) fn stop_keeping(&mut self) {
        if let Some(running) = &self.keep_job {
            self.transfers.cancel(running.transfer);
        }
    }

    /// Reads how far the copy is, and takes it in once it is written.
    pub(super) fn follow_keeping(&mut self) {
        let Some(running) = &self.keep_job else {
            return;
        };
        let saved: Option<Result<Saved, String>> = running.take();
        if saved.is_none() && !running.lost(&self.transfers) {
            if let Some(TransferState::Running(done)) = self
                .transfers
                .get(running.transfer)
                .map(|transfer| &transfer.state)
            {
                self.updater.keep_stage(Stage::Saving(*done));
            }
            return;
        }
        self.keep_job = None;
        self.updater.kept(
            saved.unwrap_or_else(|| Err(sue_lang::text("sue", "the-save-stopped").to_owned())),
        );
        self.shell.touch();
    }

    /// Sue closes: a copy still being written stops, so no half of one is
    /// left behind.
    pub(super) fn end_keeping(&mut self) {
        self.stop_keeping();
        while self.keep_job.is_some() {
            self.transfers.poll();
            self.follow_keeping();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

/// The name of the file at `path`, as people read it.
fn file_title(path: &std::path::Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
