//! Named camera views stay in the picture. The open section, working
//! name and selected row stay in the inspector.
use super::{Action, WorldTools, buttons_enabled};
use crate::{anim::motion::Ease, three::world::shots};
use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_wm::{Theme, icons::Icon, ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Remember,
    Rename(usize),
    Replace(usize),
    Delete(usize),
    Recall(usize),
    Cut(usize),
    Jump(bool),
}

#[derive(Debug, Default)]
pub(crate) struct Library {
    camera: Option<EntityId>,
    open: bool,
    manage: bool,
    selected: usize,
    pub(crate) text: String,
    interpolation: usize,
}

impl Library {
    pub(crate) fn for_camera(&self, layer: EntityId) -> Ease {
        if self.camera == Some(layer) {
            self.ease()
        } else {
            Ease::Smooth
        }
    }

    pub(crate) fn ease(&self) -> Ease {
        Ease::ALL[self.interpolation.min(Ease::ALL.len() - 1)]
    }

    pub(crate) fn saved(&mut self, index: usize) {
        self.selected = index;
        self.text.clear();
        self.manage = false;
    }
}

impl WorldTools {
    pub(super) fn shot_controls(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        world: EntityId,
        time: Option<u32>,
    ) {
        let library = &mut self.shots;
        if library.camera != Some(world) {
            *library = Library {
                camera: Some(world),
                ..Library::default()
            };
        }
        if ui::toggle_button("shots", &tr!("world-shots"), library.open)
            .full_width()
            .icon(Icon::Pin)
            .hint(&tr!("world-shots-help"))
            .show(ui, theme)
            .clicked()
        {
            library.open = !library.open;
        }
        if !library.open {
            return;
        }
        let shots = match shots::list(arena, world) {
            Ok(s) => s,
            Err(message) => {
                crate::dialogs::note(ui, &message, theme);
                return;
            }
        };
        let searchable = !shots.is_empty();
        if searchable {
            library.selected = library.selected.min(shots.len() - 1);
            let labels: Vec<_> = shots.iter().map(|s| s.name.as_str()).collect();
            let before = library.selected;
            ui::input::dropdown_wheel_on_focus(ui, |ui| {
                ui::dropdown("view", &mut library.selected, &labels)
                    .label(&tr!("world-shots-choice"))
                    .width(ui.available_width())
                    .show(ui, theme)
            });
            if before != library.selected {
                library.manage = false;
                library.text.clear();
            }
            let index = library.selected;
            let keyed = time.is_some();
            let recall = if keyed {
                tr!("world-shots-key")
            } else {
                tr!("world-shots-recall")
            };
            let help = if keyed {
                tr!("world-shots-key-help")
            } else {
                tr!("world-shots-recall-help")
            };
            let [recall, cut] = buttons_enabled(
                ui,
                theme,
                [
                    ("view-recall", Icon::KeyframeAdd, recall, help),
                    (
                        "view-cut",
                        Icon::Keyframe,
                        tr!("world-shots-cut"),
                        tr!("world-shots-cut-help"),
                    ),
                ],
                [true, keyed],
            );
            if recall.clicked() {
                self.pending = Some(Action::Shot(Request::Recall(index)));
            }
            if cut.clicked() {
                self.pending = Some(Action::Shot(Request::Cut(index)));
            }
            if !keyed {
                crate::dialogs::note(ui, &tr!("world-shots-timeline"), theme);
            }
        }
        if let Some(now) = time {
            let keys = shots::key_frames(arena, world);
            if !keys.is_empty() {
                let [prev, next] = buttons_enabled(
                    ui,
                    theme,
                    [
                        (
                            "view-prev",
                            Icon::ArrowLeft,
                            tr!("world-shots-prev"),
                            tr!("world-shots-prev-help"),
                        ),
                        (
                            "view-next",
                            Icon::ArrowRight,
                            tr!("world-shots-next"),
                            tr!("world-shots-next-help"),
                        ),
                    ],
                    [keys.iter().any(|&t| t < now), keys.iter().any(|&t| t > now)],
                );
                if prev.clicked() || next.clicked() {
                    self.pending = Some(Action::Shot(Request::Jump(next.clicked())));
                }
            }
            let ease = tr!("world-shots-ease");
            ui.label(super::super::small_text(theme)(&ease));
            let labels = Ease::ALL.map(|value| match value {
                Ease::Smooth => tr!("keyframe-smooth"),
                Ease::Linear => tr!("keyframe-linear"),
                Ease::Hold => tr!("keyframe-hold"),
            });
            ui::input::dropdown_wheel_on_focus(ui, |ui| {
                ui::dropdown("shot-ease", &mut library.interpolation, &labels)
                    .label(&ease)
                    .width(ui.available_width())
                    .show(ui, theme)
            });
        }
        let field = tr!("world-shots-name");
        ui::text_field("shot-name", &mut library.text)
            .label(&field)
            .hint(&field)
            .width(ui.available_width())
            .show(ui, theme);
        let valid = !library.text.trim().is_empty()
            && library.text.trim().chars().count() <= shots::MAX_NAME;
        let [add, manage] = buttons_enabled(
            ui,
            theme,
            [
                (
                    "shot-save",
                    Icon::Save,
                    tr!("world-shots-new"),
                    tr!("world-shots-new-help"),
                ),
                (
                    "shot-manage",
                    Icon::Edit,
                    tr!("world-shots-manage"),
                    tr!("world-shots-manage-help"),
                ),
            ],
            [shots.len() < shots::MAX_SHOTS, searchable],
        );
        if add.clicked() {
            self.pending = Some(Action::Shot(Request::Remember));
        }
        if manage.clicked() {
            library.manage = !library.manage;
        }
        if library.manage && searchable {
            let index = library.selected;
            let [rename, replace] = buttons_enabled(
                ui,
                theme,
                [
                    (
                        "shot-rename",
                        Icon::Rename,
                        tr!("world-shots-rename"),
                        tr!("world-shots-rename-help"),
                    ),
                    (
                        "shot-replace",
                        Icon::Reset,
                        tr!("world-shots-replace"),
                        tr!("world-shots-replace-help"),
                    ),
                ],
                [valid && library.text.trim() != shots[index].name, true],
            );
            if rename.clicked() {
                self.pending = Some(Action::Shot(Request::Rename(index)));
            }
            if replace.clicked() {
                self.pending = Some(Action::Shot(Request::Replace(index)));
            }
            if buttons_enabled(
                ui,
                theme,
                [(
                    "shot-remove",
                    Icon::Delete,
                    tr!("world-shots-remove"),
                    tr!("world-shots-remove-help"),
                )],
                [true],
            )[0]
            .clicked()
            {
                self.pending = Some(Action::Shot(Request::Delete(index)));
            }
        }
    }
}
