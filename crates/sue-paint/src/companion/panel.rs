//! Pair one controller. The host is created by a deliberate local press.
//! Neither opening the menu nor restoring a workspace starts a listener.
use super::*;
use crate::dialogs::note;
use egui::{Color32, ColorImage, TextureOptions};
use sue_wm::ui;

fn qr(ui: &mut Ui, text: &str, cache: &mut Option<(String, egui::TextureHandle)>) {
    if cache.as_ref().is_none_or(|(key, _)| key != text) {
        let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
            return;
        };
        let n = code.width();
        let mut image = ColorImage::filled([n + 8, n + 8], Color32::WHITE);
        for y in 0..n {
            for x in 0..n {
                if code[(x, y)] == qrcode::Color::Dark {
                    image[(x + 4, y + 4)] = Color32::BLACK;
                }
            }
        }
        *cache = Some((
            text.to_owned(),
            ui.ctx()
                .load_texture("companion-code", image, TextureOptions::NEAREST),
        ));
    }
    if let Some((_, image)) = cache {
        let width = image.size_vec2().x;
        let scale = ui.ctx().pixels_per_point();
        let cells = (ui.available_width().min(194.) * scale / width)
            .floor()
            .max(1.);
        let side = width * cells / scale;
        ui.image((image.id(), egui::Vec2::splat(side)));
    }
}

fn display_code(ui: &mut Ui, code: &str) {
    ui.label(egui::RichText::new(code).monospace().strong().size(28.))
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, code));
}

impl Companion {
    fn choose(&mut self, ui: &mut Ui, theme: &Theme, interactive: bool) {
        if self.choices.is_empty() {
            return;
        }
        if !interactive {
            self.chosen = self.choices.len() - 1;
        }
        let local = cfg!(target_arch = "wasm32");
        if local {
            note(ui, &tr!("companion-web"), theme);
        } else {
            if self.choices.len() > 1 && interactive {
                let choices = self
                    .choices
                    .iter()
                    .map(|ip| {
                        if ip.is_loopback() {
                            tr!("companion-local")
                        } else {
                            ip.to_string()
                        }
                    })
                    .collect::<Vec<_>>();
                ui::dropdown("companion-net", &mut self.chosen, &choices)
                    .label(&tr!("companion-net"))
                    .show(ui, theme);
            }
            if self.choices[self.chosen].is_loopback() {
                note(ui, &tr!("companion-loop"), theme);
            } else {
                note(ui, &tr!("companion-how"), theme);
                note(ui, &tr!("companion-warning"), theme);
            }
        }
        if let Some(why) = &self.failure {
            note(ui, why, theme);
        }
        if ui::button("companion-start", &tr!("companion-start"))
            .primary()
            .show(ui, theme)
            .clicked()
        {
            let page = session::page();
            match Host::start(self.choices[self.chosen], &page) {
                Ok(host) => {
                    self.host = Some(host);
                    self.failure = None;
                }
                Err(err) => self.failure = Some(tr!("companion-error", why = crate::why(&err))),
            }
        }
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        picture: EntityId,
        interactive: bool,
    ) -> Outcome {
        let Some(host) = self.host.as_ref() else {
            self.choose(ui, theme, interactive);
            return Outcome::Open;
        };
        match host.status() {
            Status::Waiting => {
                self.shown = None;
                let address = host.url();
                let code = host.code();
                if !cfg!(target_arch = "wasm32") {
                    if self.choices[self.chosen].is_loopback() {
                        note(ui, &tr!("companion-loop"), theme);
                    } else {
                        note(ui, &tr!("companion-invite"), theme);
                        ui.vertical_centered(|ui| {
                            qr(ui, &format!("{address}#{code}"), &mut self.code)
                        });
                    }
                } else {
                    note(ui, &tr!("companion-web"), theme);
                }
                ui.vertical_centered(|ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&address).monospace()).wrap())
                        .widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Label, true, address.as_str())
                        });
                    display_code(ui, &code);
                });
                if let Some(why) = &self.failure {
                    note(ui, why, theme);
                }
                if cfg!(target_arch = "wasm32")
                    && ui::button("companion-launch", &tr!("companion-launch"))
                        .primary()
                        .show(ui, theme)
                        .clicked()
                {
                    self.failure = if session::open(host) {
                        None
                    } else {
                        Some(tr!("companion-popup"))
                    };
                }
                ui.horizontal_wrapped(|ui| {
                    if ui::button("companion-copy", &tr!("companion-copy"))
                        .show(ui, theme)
                        .clicked()
                    {
                        ui.ctx().copy_text(address);
                    }
                    if ui::button("companion-next", &tr!("companion-next"))
                        .show(ui, theme)
                        .clicked()
                    {
                        host.reject();
                    }
                });
            }
            Status::Pending { peer, check } => {
                self.code = None;
                let peer = session::peer(peer);
                note(ui, &tr!("companion-pending", peer = peer), theme);
                note(ui, &tr!("companion-readout-consent"), theme);
                ui.vertical_centered(|ui| display_code(ui, &check));
                let ready = self.shown.as_ref() == Some(&check);
                self.shown = Some(check.clone());
                if ui::button("companion-decline", &tr!("companion-decline"))
                    .show(ui, theme)
                    .clicked()
                {
                    host.reject();
                    self.shown = None;
                } else if ui::button("companion-approve", &tr!("companion-approve"))
                    .enabled(ready)
                    .primary()
                    .show(ui, theme)
                    .clicked()
                {
                    host.allow(&check);
                    if matches!(host.status(), Status::Connected { .. }) {
                        self.shown = None;
                        self.bound = Some(picture);
                        return Outcome::Ok;
                    }
                }
            }
            Status::Connected { peer } => {
                ui.label(
                    egui::RichText::new(tr!("companion-active", peer = session::peer(peer)))
                        .strong(),
                );
                note(ui, &tr!("companion-where"), theme);
                note(ui, &tr!("companion-ended-help"), theme);
            }
            Status::Stopped => return Outcome::Cancel,
        }
        if ui::button("companion-end", &tr!("companion-end"))
            .show(ui, theme)
            .clicked()
        {
            *self = Self::default();
            return Outcome::Cancel;
        }
        Outcome::Open
    }
}
