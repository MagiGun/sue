//! Save your things: the step before an update, and the button in
//! Settings, Updates. A new version of Sue need not read what an older
//! one made (backbone rule 4), so nobody updates without being offered a
//! copy of their projects, brushes and materials in a folder of theirs.
//!
//! This is only what the window shows and answers. The runtime gathers
//! the things and writes them ([`sue_wm::keepsakes`]).

use std::path::PathBuf;

use egui::{Label, RichText};
use sue_wm::Theme;
use sue_wm::keepsakes::Saved;
use sue_wm::ui::{self, Space, TextRole};

use crate::update::{Look, button, heading, muted};

/// Where the copy goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Documents(PathBuf),
    Downloads(PathBuf),
    /// A folder the person picked, once they did.
    Other(Option<PathBuf>),
}

impl Place {
    fn label(&self) -> String {
        match self {
            Self::Documents(_) => tr!("keep-documents"),
            Self::Downloads(_) => tr!("keep-downloads"),
            Self::Other(_) => tr!("keep-other"),
        }
    }

    fn path(&self) -> Option<&PathBuf> {
        match self {
            Self::Documents(path) | Self::Downloads(path) => Some(path),
            Self::Other(path) => path.as_ref(),
        }
    }
}

/// How far it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Stage {
    Asking,
    /// How much is written, 0 to 1.
    Saving(f32),
    /// Written, all of it or without what [`Saved::left`] names.
    Saved(Saved),
    Failed(String),
}

/// What was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// Write everything into a new folder in here.
    Save(PathBuf),
    /// Ask for a folder.
    Pick,
    /// Stop writing.
    Stop,
    /// Go on with the update.
    GoOn,
    /// Show the folder in the file manager.
    Show(PathBuf),
    /// Back to where the person came from.
    Back,
}

/// The step, while it shows.
#[derive(Debug)]
pub(crate) struct Keep {
    /// An update goes on after it. `false` when asked for by itself.
    pub updating: bool,
    pub stage: Stage,
    /// The person pressed Stop and the job has not ended yet.
    pub stopping: bool,
    groups: Vec<(String, usize)>,
    places: Vec<Place>,
    chosen: usize,
}

impl Keep {
    /// Offers to save `groups` (what there is and how many) into
    /// Documents, Downloads (where this system has them) or a folder the
    /// person picks.
    pub fn new(
        updating: bool,
        groups: Vec<(String, usize)>,
        documents: Option<PathBuf>,
        downloads: Option<PathBuf>,
    ) -> Self {
        let mut places: Vec<Place> = Vec::new();
        places.extend(documents.map(Place::Documents));
        places.extend(downloads.map(Place::Downloads));
        places.push(Place::Other(None));
        Self {
            updating,
            stage: Stage::Asking,
            stopping: false,
            groups,
            places,
            chosen: 0,
        }
    }

    /// Takes the folder the person picked.
    pub fn picked(&mut self, folder: PathBuf) {
        self.chosen = self.places.len() - 1;
        self.places[self.chosen] = Place::Other(Some(folder));
    }

    /// The folder the copy goes into, once there is one.
    pub fn place(&self) -> Option<&PathBuf> {
        self.places[self.chosen].path()
    }

    /// Draws the step in the update window.
    pub fn body(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<Answer> {
        match &self.stage {
            Stage::Asking => self.asking(ui, theme),
            Stage::Saving(done) => {
                let done = *done;
                heading(ui, theme, &tr!("keep-saving"));
                ui.add_space(theme.space(Space::P4));
                ui::progress_bar(done.clamp(0.0, 1.0))
                    .label(&tr!("keep-saving"))
                    .show(ui, theme);
                ui.add_space(theme.space(Space::P8));
                button(ui, theme, "sue-keep-stop", &tr!("keep-stop"), Look::Plain)
                    .then_some(Answer::Stop)
            }
            Stage::Saved(saved) => {
                let saved = saved.clone();
                self.saved(ui, theme, &saved)
            }
            Stage::Failed(error) => {
                let error = error.clone();
                heading(ui, theme, &tr!("keep-failed"));
                muted(ui, theme, &error);
                ui.add_space(theme.space(Space::P8));
                let mut answer = None;
                ui.horizontal_wrapped(|ui| {
                    if button(
                        ui,
                        theme,
                        "sue-keep-again",
                        &tr!("update-try-again"),
                        Look::Main,
                    ) {
                        self.stage = Stage::Asking;
                    }
                    if button(ui, theme, "sue-keep-back", &tr!("keep-back"), Look::Quiet) {
                        answer = Some(Answer::Back);
                    }
                });
                answer
            }
        }
    }

    fn asking(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Option<Answer> {
        let mut answer = None;
        let updating = self.updating;
        heading(
            ui,
            theme,
            &if updating {
                tr!("keep-title")
            } else {
                tr!("keep-things")
            },
        );
        muted(
            ui,
            theme,
            &if updating {
                tr!("keep-why")
            } else {
                tr!("keep-things-why")
            },
        );
        ui.add_space(theme.space(Space::P8));
        let what: Vec<String> = self
            .groups
            .iter()
            .map(|(group, count)| tr!("keep-count", group = group.as_str(), count = *count))
            .collect();
        line(ui, theme, &what.join(", "));
        ui.add_space(theme.space(Space::P8));
        let labels: Vec<String> = self.places.iter().map(Place::label).collect();
        let strip = ui::segmented("sue-keep-place", &labels, Some(self.chosen)).show(ui, theme);
        if let Some(chosen) = strip.picked {
            self.chosen = chosen;
            if matches!(self.places[chosen], Place::Other(_)) {
                answer = Some(Answer::Pick);
            }
        }
        match self.place() {
            Some(path) => muted(
                ui,
                theme,
                &tr!("keep-into", path = path.display().to_string()),
            ),
            None => {
                if button(ui, theme, "sue-keep-pick", &tr!("keep-pick"), Look::Plain) {
                    answer = Some(Answer::Pick);
                }
            }
        }
        ui.add_space(theme.space(Space::P8));
        ui.horizontal_wrapped(|ui| {
            let save = if updating {
                tr!("keep-save-and-update")
            } else {
                tr!("keep-save")
            };
            if button(ui, theme, "sue-keep-save", &save, Look::Main) {
                answer = Some(match self.place() {
                    Some(path) => Answer::Save(path.clone()),
                    None => Answer::Pick,
                });
            }
            if updating && button(ui, theme, "sue-keep-skip", &tr!("keep-skip"), Look::Plain) {
                answer = Some(Answer::GoOn);
            }
            let back = if updating {
                tr!("keep-back")
            } else {
                tr!("update-close")
            };
            if button(ui, theme, "sue-keep-back", &back, Look::Quiet) {
                answer = Some(Answer::Back);
            }
        });
        answer
    }

    /// Everything was written: the way to it. What could not be written is
    /// named, and an update waits until the person has seen that.
    fn saved(&self, ui: &mut egui::Ui, theme: &Theme, saved: &Saved) -> Option<Answer> {
        let mut answer = None;
        heading(
            ui,
            theme,
            &if saved.left.is_empty() {
                tr!("keep-saved")
            } else {
                tr!("keep-partly")
            },
        );
        muted(
            ui,
            theme,
            &tr!("keep-saved-in", path = saved.folder.display().to_string()),
        );
        if !saved.left.is_empty() {
            ui.add_space(theme.space(Space::P8));
            ui::ScrollView::vertical("sue-keep-left")
                .max_height(theme.space(Space::P48) * 3.0)
                .auto_shrink(false, true)
                .show(ui, theme, |ui| {
                    for left in &saved.left {
                        line(ui, theme, left);
                    }
                });
        }
        ui.add_space(theme.space(Space::P8));
        ui.horizontal_wrapped(|ui| {
            if self.updating && button(ui, theme, "sue-keep-go-on", &tr!("keep-go-on"), Look::Main)
            {
                answer = Some(Answer::GoOn);
            }
            if button(ui, theme, "sue-keep-show", &tr!("keep-show"), Look::Plain) {
                answer = Some(Answer::Show(saved.folder.clone()));
            }
            let back = if self.updating {
                tr!("keep-back")
            } else {
                tr!("update-close")
            };
            if button(ui, theme, "sue-keep-back", &back, Look::Quiet) {
                answer = Some(Answer::Back);
            }
        });
        answer
    }
}

/// A line in the main text color.
fn line(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add(
        Label::new(
            RichText::new(text)
                .font(theme.text_font(TextRole::Body))
                .color(theme.text),
        )
        .wrap(),
    );
}
