//! The About Sue dialog: Sue's Appropriate Legal Notices on a screen.
//!
//! It shows the logo, the name and what it stands for, the version, the
//! copyright, the author's attribution, a short word on the license and
//! the lack of a warranty, and the people who helped make it. Its footer
//! opens the license (the `NOTICE` and `LICENSE` files built into Sue, so
//! it works offline), opens the source code in the system's browser, or
//! closes it. The fixed lines live in [`crate::about`], never in a
//! language file.

use egui::{Label, RichText, Vec2};

use super::{Shell, ShellIo};
use crate::about::{
    ATTRIBUTION, COPYRIGHT, FONT_LICENSES, LICENSE, LONG_NAME, NAME, NOTICE, SOURCE, contributors,
};
use crate::ui::{Answer, Dialog, ScrollView, Space, TextRole};
use crate::{ShellRequest, Theme};

/// How wide the About page is, in points.
const ABOUT_WIDTH: f32 = 460.0;

/// How wide the license page is, in points: room for its lines of about
/// 80 characters in Mono.
const LICENSE_WIDTH: f32 = 640.0;

/// How tall the license page's text is at most, in points; less on a
/// short window.
const LICENSE_HEIGHT: f32 = 520.0;

/// The share of the window's height the license text may take.
const LICENSE_SHARE: f32 = 0.6;

/// The side of the logo, in points.
const LOGO: f32 = 64.0;

/// Which page of the dialog shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AboutPage {
    /// The notices, with License, Source code and Close.
    Main,
    /// The notice and license texts.
    License,
}

/// A line of text in `role` and `color`, selectable, wrapping.
fn line(ui: &mut egui::Ui, theme: &Theme, text: &str, role: TextRole, color: egui::Color32) {
    ui.add(
        Label::new(RichText::new(text).font(theme.text_font(role)).color(color))
            .selectable(true)
            .wrap(),
    );
}

impl Shell {
    /// Opens the About Sue dialog on its first page.
    pub fn open_about(&mut self) {
        self.dismiss_overlays();
        self.about = Some(AboutPage::Main);
        self.touch();
    }

    /// `true` while the About Sue dialog is open.
    #[must_use]
    pub fn about_open(&self) -> bool {
        self.about.is_some()
    }

    /// `true` while the About Sue dialog shows the license.
    #[must_use]
    pub fn about_license_open(&self) -> bool {
        self.about == Some(AboutPage::License)
    }

    /// Opens the license page of the About Sue dialog (scripted runs, and
    /// the dialog's License button).
    pub fn open_about_license(&mut self) {
        self.about = Some(AboutPage::License);
        self.touch();
    }

    /// Closes the About Sue dialog.
    pub fn close_about(&mut self) {
        self.about = None;
        self.touch();
    }

    pub(super) fn about_ui(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        match self.about {
            None => {}
            Some(AboutPage::Main) => self.about_main(ctx, io, theme),
            Some(AboutPage::License) => self.about_license(ctx, theme),
        }
    }

    fn about_main(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        let title = tr!("about-sue");
        let dialog = Dialog::new("sue-about", &title, theme)
            .width(ABOUT_WIDTH)
            .extra(tr!("about-license"))
            .alternate(tr!("about-source-code"))
            .cancel_as(tr!("about-close"))
            .scrim_cancels();
        let response = dialog.show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(LOGO), egui::Sense::hover());
                crate::brand::AppIcon::from_rice(&io.world.rice).paint(
                    ui.painter(),
                    &mut *io.textures,
                    rect,
                );
                ui.add_space(theme.space(Space::P8));
                line(ui, theme, NAME, TextRole::Heading, theme.text);
                line(ui, theme, LONG_NAME, TextRole::Body, theme.text_muted());
                ui.add_space(theme.space(Space::P12));
                let version = tr!("about-version", version = sue_core::SUE_VERSION);
                line(ui, theme, &version, TextRole::Body, theme.text);
                ui.add_space(theme.space(Space::P12));
                line(ui, theme, COPYRIGHT, TextRole::Body, theme.text);
                line(ui, theme, ATTRIBUTION, TextRole::Body, theme.text);
                ui.add_space(theme.space(Space::P12));
                line(
                    ui,
                    theme,
                    &tr!("about-free-software"),
                    TextRole::Body,
                    theme.text_muted(),
                );
                ui.add_space(theme.space(Space::P12));
                let title = tr!("about-contributors");
                line(ui, theme, &title, TextRole::Body, theme.text);
                for (group, names) in contributors() {
                    let names = names.join(", ");
                    let text = match group {
                        "Code" => tr!("about-contributors-code", names = names),
                        "Reports and ideas" => tr!("about-contributors-ideas", names = names),
                        other => format!("{other}: {names}"),
                    };
                    line(ui, theme, &text, TextRole::Body, theme.text_muted());
                }
            });
        });
        match response.answer {
            Some(Answer::Extra) => self.open_about_license(),
            Some(Answer::Alternate) => io
                .requests
                .push(ShellRequest::Command(format!("open-url:{SOURCE}"))),
            Some(Answer::Cancel) => self.close_about(),
            Some(Answer::Accept) | None => {}
        }
    }

    fn about_license(&mut self, ctx: &egui::Context, theme: &Theme) {
        let title = tr!("about-license");
        let height = LICENSE_HEIGHT.min(ctx.content_rect().height() * LICENSE_SHARE);
        let dialog = Dialog::new("sue-about-license", &title, theme)
            .width(LICENSE_WIDTH)
            .height(height)
            .accept(tr!("about-back"))
            .cancel_as(tr!("about-close"));
        let response = dialog.show(ctx, |ui| {
            ScrollView::vertical("sue-about-license-text").show(ui, theme, |ui| {
                line(ui, theme, NOTICE, TextRole::Mono, theme.text);
                ui.add_space(theme.space(Space::P16));
                line(ui, theme, LICENSE, TextRole::Mono, theme.text);
                ui.add_space(theme.space(Space::P16));
                line(ui, theme, FONT_LICENSES, TextRole::Mono, theme.text);
            });
        });
        match response.answer {
            Some(Answer::Accept) => {
                self.about = Some(AboutPage::Main);
                self.touch();
            }
            Some(Answer::Cancel) => self.close_about(),
            Some(Answer::Alternate | Answer::Extra) | None => {}
        }
    }
}
