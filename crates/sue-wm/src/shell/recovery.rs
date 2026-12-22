//! The same project recovery dialog is available in a studio and on Sue START.

use super::{Shell, ShellIo};
use crate::ui::{
    Answer, Density, Dialog, ListRow, ScrollView, Space, Tip, button, divider, heading, list_row,
    text_field, tooltip,
};
use crate::{RecoveryPoint, RecoveryPoints, ShellRequest, Theme, WorkList, ago, unix_now};

#[derive(Default)]
pub(super) struct RecoveryDialog {
    name: String,
    points: Vec<RecoveryPoint>,
    unreadable: usize,
    selected: Option<sue_core::EntityId>,
    first: bool,
}

impl Shell {
    /// Someone can reopen the list before a background write finishes.
    /// Keep what they are typing and refresh the choices in place.
    pub fn refresh_recovery(&mut self, work: &WorkList) {
        let Some(dialog) = self.recovery.as_mut() else {
            return;
        };
        let Some(store) = work.recovery_points() else {
            self.recovery = None;
            self.notify(tr!("recovery-unavailable"), true);
            return;
        };
        match store.list() {
            Ok((points, unreadable)) => {
                dialog.selected = dialog
                    .selected
                    .filter(|id| points.iter().any(|p| p.id == *id));
                dialog.points = points;
                dialog.unreadable = unreadable;
                self.touch();
            }
            Err(error) => {
                self.recovery = None;
                self.notify(tr!("recovery-list-failed", error = error), true);
            }
        }
    }

    pub(super) fn open_recovery(&mut self, work: &WorkList) {
        self.dismiss_overlays();
        self.recovery = Some(RecoveryDialog {
            first: true,
            ..RecoveryDialog::default()
        });
        self.refresh_recovery(work);
    }

    pub(super) fn recovery_ui(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        let Some(dialog) = self.recovery.as_mut() else {
            return;
        };
        let title = tr!("recovery-points");
        let result = Dialog::new("sue-recovery-points", &title, theme)
            .width(510.0)
            .accept(tr!("recovery-copy"))
            .accept_enabled(dialog.selected.is_some())
            .cancel_as(tr!("about-close"))
            .enter_is_the_bodys()
            .show(ctx, |ui| {
                let mut create = false;
                if !io.world.arena.is_empty() {
                    create = dialog.new_point(ui, theme);
                    ui.add_space(theme.space(Space::P8));
                    divider(ui, theme);
                }
                dialog.list(ui, theme);
                create
            });
        let request = match result.answer {
            Some(Answer::Accept) => dialog.selected.map(ShellRequest::CopyRecoveryPoint),
            Some(_) => None,
            None if result.inner => Some(ShellRequest::CreateRecoveryPoint(std::mem::take(
                &mut dialog.name,
            ))),
            None => return,
        };
        self.recovery = None;
        self.touch();
        if let Some(request) = request {
            io.requests.push(request);
        }
    }
}

impl RecoveryDialog {
    fn new_point(&mut self, ui: &mut egui::Ui, theme: &Theme) -> bool {
        let label = tr!("recovery-name");
        heading(ui, &label, theme);
        let input = text_field("recovery-name", &mut self.name)
            .label(&label)
            .hint(&tr!("recovery-example"))
            .width(ui.available_width())
            .show(ui, theme);
        // A dialog's measuring pass is hidden and cannot retain focus.
        if ui.is_visible() && ui.is_enabled() && std::mem::take(&mut self.first) {
            input.request_focus();
        }
        let enabled = RecoveryPoint::valid_name(&self.name);
        let clicked = button("recovery-create", &tr!("recovery-create"))
            .enabled(enabled)
            .show(ui, theme)
            .clicked();
        if !enabled && !self.name.trim().is_empty() {
            ui.label(tr!("recovery-name-length"));
        }
        ui.label(tr!("recovery-retention", count = RecoveryPoints::KEEP));
        enabled
            && (clicked || (input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
    }

    fn list(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        heading(ui, &tr!("recovery-saved"), theme);
        if self.unreadable > 0 {
            ui.label(tr!("recovery-unreadable", count = self.unreadable));
        }
        if self.points.is_empty() {
            // A full-height empty state makes a size-to-content window
            // grow each frame, pulling Create away from the pointer.
            ui.label(tr!("recovery-empty"));
            return;
        }
        ui.label(tr!("recovery-hint"));
        let now = unix_now();
        let height = ListRow::height(theme, Density::of(ui), true);
        ScrollView::vertical("recovery-list")
            .max_height(height * 5.25)
            .auto_shrink(false, true)
            .show_rows(ui, theme, height, self.points.len(), |ui, rows| {
                for point in &self.points[rows] {
                    let age = ago(point.at(), now);
                    let row = list_row(point.id, point.name())
                        .detail(point.title())
                        .note(&age)
                        .selected(self.selected == Some(point.id))
                        .show(ui, theme);
                    let stamp = point.timestamp();
                    let tip = Tip::new(&point.source).help(&stamp);
                    if tooltip(row.response, &tip, theme).clicked() {
                        self.selected = Some(point.id);
                    }
                }
            });
        if let Some(point) = self.points.iter().find(|p| Some(p.id) == self.selected) {
            ui.label(format!("{}   {}", point.timestamp(), point.source));
        }
    }
}
