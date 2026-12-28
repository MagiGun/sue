//! Start a temporary local source only after the artist requests it.
use super::*;
use std::time::Duration;
use sue_wm::ui;

#[derive(Clone)]
pub(super) struct Broadcast {
    receiver: bool,
    port: String,
    copied: bool,
}

impl Default for Broadcast {
    fn default() -> Self {
        Self {
            receiver: false,
            port: "39539".into(),
            copied: false,
        }
    }
}

impl Broadcast {
    pub(super) fn port(&self) -> Result<Option<u16>, String> {
        if !self.receiver {
            return Ok(None);
        }
        self.port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p >= 1024)
            .map(Some)
            .ok_or_else(|| tr!("avatar-live-port-range"))
    }
}

impl Review {
    pub(super) fn broadcast(&mut self, ui: &mut Ui, theme: &Theme) {
        super::super::label(ui, &tr!("avatar-live"), theme);
        let field = &mut self.broadcast;
        if let Some(host) = &self.cache.live {
            if !host.running() {
                self.cache.live = None;
                self.message = Some(tr!("avatar-live-failed"));
                return;
            }
            note(ui, &tr!("avatar-live-on"), theme);
            if let Some(port) = host.vmc_port() {
                let status = if host.tracking() {
                    tr!("avatar-live-input")
                } else {
                    tr!("avatar-live-waiting")
                };
                note(
                    ui,
                    &tr!("avatar-live-data", status = status, port = port.to_string()),
                    theme,
                );
            }
            let label = if field.copied {
                tr!("avatar-live-copied")
            } else {
                tr!("avatar-live-copy")
            };
            if ui::button("avatar-live-copy", &label)
                .primary()
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                ui.ctx().copy_text(host.url().to_owned());
                field.copied = true;
            }
            if ui::button("avatar-live-stop", &tr!("avatar-live-stop"))
                .full_width()
                .show(ui, theme)
                .clicked()
            {
                self.cache.live = None;
                field.copied = false;
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(400));
                note(ui, &tr!("avatar-live-hint"), theme);
            }
            return;
        }
        note(ui, &tr!("avatar-live-about"), theme);
        if ui::checkbox("avatar-vmc", &tr!("avatar-vmc"), field.receiver)
            .show(ui, theme)
            .clicked()
        {
            field.receiver = !field.receiver;
        }
        if field.receiver {
            note(ui, &tr!("avatar-live-port"), theme);
            ui::text_field("avatar-vmc-port", &mut field.port)
                .label(&tr!("avatar-vmc-port-field"))
                .show(ui, theme);
            if let Err(message) = field.port() {
                note(ui, &message, theme);
            }
        }
        if ui::button("avatar-live-start", &tr!("avatar-live-start"))
            .enabled(field.port().is_ok())
            .full_width()
            .show(ui, theme)
            .clicked()
        {
            field.copied = false;
            self.start_export(ui, true);
        }
    }
}
