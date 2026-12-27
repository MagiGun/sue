//! The notices (the toast stack) at the bottom of the page.

use std::path::PathBuf;
use std::time::Duration;

use egui::Rect;
use sue_platform::time::Instant;

use super::{Shell, ShellIo};
use crate::ui::{Toast, ToastEvent};
use crate::{ShellRequest, Theme};

impl Shell {
    /// Puts a notice on the stack for `stay`, worn as an error, a saved
    /// file (which offers to show the file, `reveal`) or plain news.
    pub(super) fn push_notice(
        &mut self,
        text: &str,
        error: bool,
        stay: Duration,
        reveal: Option<PathBuf>,
    ) {
        // Keep the status text and path for callers and accessibility. A
        // hidden notice should never occupy the canvas or cover a warning.
        if !error && !self.config.show_notifications {
            return;
        }
        let toast = if error {
            Toast::error(text)
        } else if reveal.is_some() {
            Toast::success(text).action(tr!("show-in-folder"))
        } else {
            Toast::info(text)
        };
        let id = self.toasts.push(toast.seconds(stay.as_secs_f32()));
        // Each saved file's notice keeps its own file, whatever is said
        // after it; the same words again are the same notice.
        if let Some(path) = reveal {
            self.revealed.retain(|(shown, _)| *shown != id);
            self.revealed.push((id, path));
        }
    }

    /// Puts up a notice of plain news with an Undo button, which asks for
    /// `undo` (kept work just thrown away comes back).
    pub fn notify_undoable(&mut self, text: impl Into<String>, undo: ShellRequest) {
        let text = text.into();
        let stay = self.config.message_duration.max(Duration::from_secs(10));
        let id = self.toasts.push(
            Toast::info(&text)
                .action(tr!("undo"))
                .seconds(stay.as_secs_f32()),
        );
        self.undoable.retain(|(shown, _)| *shown != id);
        self.undoable.push((id, undo));
        self.message = Some((text, false, Instant::now() + stay));
        self.message_path = None;
        self.touch();
    }

    /// The notices, at the bottom of `room` (the page, so they never
    /// cover the bar). A saved file's shows the file
    /// in its folder when its button is pressed.
    pub(super) fn notice_ui(
        &mut self,
        ctx: &egui::Context,
        room: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) {
        self.working_notices(io);
        for event in self.toasts.show(ctx, room, theme) {
            let (ToastEvent::Action(id) | ToastEvent::Dismissed(id) | ToastEvent::Expired(id)) =
                event;
            if let Some(at) = self.working.iter().position(|(_, shown)| *shown == id) {
                let (transfer, _) = self.working.remove(at);
                match event {
                    // Cancel: the work stops, and whoever started it says
                    // that nothing was written.
                    ToastEvent::Action(_) => io.transfers.cancel(transfer),
                    // Closed: it goes on, in the Transfers list.
                    ToastEvent::Dismissed(_) | ToastEvent::Expired(_) => {
                        self.hidden.push(transfer);
                    }
                }
                continue;
            }
            if let Some(at) = self.next_steps.iter().position(|(shown, _)| *shown == id) {
                let (_, then) = self.next_steps.remove(at);
                if matches!(event, ToastEvent::Action(_)) {
                    io.requests.push(then);
                }
                continue;
            }
            if let Some(at) = self.undoable.iter().position(|(shown, _)| *shown == id) {
                let (_, undo) = self.undoable.remove(at);
                if matches!(event, ToastEvent::Action(_)) {
                    io.requests.push(undo);
                }
                continue;
            }
            let Some(at) = self.revealed.iter().position(|(shown, _)| *shown == id) else {
                continue;
            };
            let (_, path) = self.revealed.remove(at);
            if matches!(event, ToastEvent::Action(_)) {
                io.requests.push(ShellRequest::Command(format!(
                    "reveal-file:{}",
                    path.display()
                )));
            }
        }
        // Notices taken away without a word (all at once) leave no file.
        let toasts = &self.toasts;
        self.revealed.retain(|(id, _)| toasts.get(*id).is_some());
        self.next_steps.retain(|(id, _)| toasts.get(*id).is_some());
        self.undoable.retain(|(id, _)| toasts.get(*id).is_some());
    }

    /// Keeps a notice for every noticed transfer that runs: put up when
    /// it starts, its bar moved on as it goes, sent away when it ends
    /// (the work then says how it went in a notice of its own).
    fn working_notices(&mut self, io: &mut ShellIo<'_>) {
        let transfers = &*io.transfers;
        let toasts = &mut self.toasts;
        self.working.retain(|(transfer, toast)| {
            match transfers.get(*transfer).map(|found| &found.state) {
                Some(crate::TransferState::Running(fraction)) => {
                    toasts.set_progress(*toast, *fraction);
                    true
                }
                _ => {
                    toasts.dismiss(*toast);
                    false
                }
            }
        });
        for transfer in transfers.list() {
            let crate::TransferState::Running(fraction) = transfer.state else {
                continue;
            };
            if !transfer.noticed
                || self.hidden.contains(&transfer.id)
                || self.working.iter().any(|(id, _)| *id == transfer.id)
            {
                continue;
            }
            let text = match transfer.kind {
                crate::TransferKind::Export => tr!("exporting-file", name = transfer.label.clone()),
                crate::TransferKind::Import => tr!("importing-file", name = transfer.label.clone()),
                crate::TransferKind::Copy => tr!("copying-file", name = transfer.label.clone()),
            };
            let toast = self
                .toasts
                .push(Toast::info(text).progress(fraction).action(tr!("cancel")));
            self.working.push((transfer.id, toast));
        }
        self.hidden
            .retain(|id| transfers.get(*id).is_some_and(|found| !found.finished()));
    }

    /// The notice of the noticed transfer `id` while it runs and shows
    /// (scripted runs and tests).
    #[must_use]
    pub fn working_notice_rects(&self, id: u64) -> Option<crate::ui::ToastRects> {
        self.working
            .iter()
            .find(|(transfer, _)| *transfer == id)
            .and_then(|(_, toast)| self.toasts.rects(*toast))
    }

    /// How many notices the stack holds, those leaving included.
    #[must_use]
    pub fn notices(&self) -> usize {
        self.toasts.len()
    }

    /// Takes every notice away at once, without a word (scripted runs:
    /// a tour that shows notices puts the window back as it found it).
    pub fn clear_notices(&mut self) {
        self.toasts.clear();
        self.revealed.clear();
        self.undoable.clear();
        self.working.clear();
        self.touch();
    }

    /// The band the notices took in the last frame: from the top of the
    /// highest to the bottom of their room, across the room. `None` when
    /// none showed.
    #[must_use]
    pub fn notices_area(&self) -> Option<Rect> {
        self.toasts.area()
    }

    /// The layer the notices were drawn on in the last frame: under the
    /// dialogs' while a modal dialog is open, over everything else
    /// otherwise.
    #[must_use]
    pub fn notices_layer(&self) -> Option<egui::LayerId> {
        self.toasts.layer()
    }

    /// Where the notice of the last saved file and its buttons were drawn
    /// last, while it shows (scripted runs and tests).
    #[must_use]
    pub fn saved_notice_rects(&self) -> Option<crate::ui::ToastRects> {
        self.revealed
            .last()
            .and_then(|(id, _)| self.toasts.rects(*id))
    }

    /// Where the newest notice that offers Undo and its buttons were
    /// drawn last, while it shows (scripted runs and tests).
    #[must_use]
    pub fn undo_notice_rects(&self) -> Option<crate::ui::ToastRects> {
        self.undoable
            .last()
            .and_then(|(id, _)| self.toasts.rects(*id))
    }
}
