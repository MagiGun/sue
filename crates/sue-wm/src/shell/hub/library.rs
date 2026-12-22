//! The START gallery uses the same local labels and favorites as Files.
//! Only explicit catalog actions change them. Filtering and browsing do
//! not refresh a project's last-opened time or write to its file.
use super::*;
use crate::ui::{Answer, Dialog, Radius, checkbox, dropdown, icon_button, text_field};
use crate::{LabelEdit, WorkList};

#[derive(Default)]
pub(super) struct Library {
    pub(super) favorites: bool,
    pub(super) tags: bool,
    pub(super) label: Option<String>,
    pub(super) extra: usize,
    pub(super) remaining: usize,
    editor: Option<Labels>,
    pub(super) favorite_rect: Option<Rect>,
    pub(super) tags_rect: Option<Rect>,
    pub(super) more_rect: Option<Rect>,
    pub(super) field_rect: Option<Rect>,
    pub(super) submit_rect: Option<Rect>,
}

struct Labels {
    path: PathBuf,
    list: Vec<(String, bool)>,
    new: String,
}

impl Library {
    pub(super) fn begin_frame(&mut self) {
        self.favorite_rect = None;
        self.tags_rect = None;
        self.more_rect = None;
        self.field_rect = None;
        self.submit_rect = None;
    }

    pub(super) fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub(super) fn start_editor(&mut self, path: PathBuf, work: &WorkList) {
        let list = work
            .labels()
            .iter()
            .map(|label| (label.clone(), work.has_label(&path, label)))
            .collect();
        self.editor = Some(Labels {
            path,
            list,
            new: String::new(),
        });
    }

    pub(super) fn editor(&mut self, ctx: &egui::Context, io: &mut ShellIo<'_>, theme: &Theme) {
        let Some(edit) = &mut self.editor else { return };
        let title = tr!("start-label-edit");
        let mut field = None;
        let host = Dialog::new("start-label-editor", &title, theme)
            .width(380.)
            .accept(tr!("save"))
            .cancel_as(tr!("cancel"));
        let shown = host.show(ctx, |ui| {
            let title = edit.path.file_name().unwrap_or_default().to_string_lossy();
            ui.strong(title.as_ref());
            ui.weak(tr!("start-label-help"));
            let hint = tr!("start-label-new");
            let response = text_field(("start-new-label", &edit.path), &mut edit.new)
                .hint(&hint)
                .label(&hint)
                .show(ui, theme);
            field = Some(response.rect);
            for (name, on) in &mut edit.list {
                if checkbox(("start-check", name.as_str()), name, *on)
                    .show(ui, theme)
                    .clicked()
                {
                    *on = !*on;
                }
            }
        });
        self.field_rect = field;
        self.submit_rect = shown.button_rect(Answer::Accept);
        if let Some(answer) = shown.answer {
            if answer == Answer::Accept {
                let names = edit
                    .list
                    .iter()
                    .filter(|(_, on)| *on)
                    .map(|(name, _)| name.clone())
                    .chain(std::iter::once(edit.new.trim().to_owned()))
                    .collect();
                io.requests.push(ShellRequest::Labels(LabelEdit::ForFile {
                    path: edit.path.clone(),
                    names,
                }));
            }
            self.editor = None;
            ctx.request_repaint();
        }
    }

    pub(super) fn filter(&mut self, work: &WorkList, recent: &mut Vec<Recent>, query: &str) {
        if self.favorites {
            recent.retain(|item| item.kept.is_none() && work.is_favorite(&item.path));
            // Stars outlive the 100-item recent list. Only a deliberate
            // visit to Favorites can show an older file here.
            let mut known = recent
                .iter()
                .map(|item| item.path.clone())
                .collect::<std::collections::HashSet<_>>();
            for path in work.favorite_paths() {
                if known.insert(path.clone()) {
                    let entry = crate::RecentFile {
                        path: path.clone(),
                        opened: 0,
                        saved: 0,
                        page: None,
                    };
                    let title = entry.title();
                    let icon = if entry.is_project() {
                        Icon::Projects
                    } else {
                        Icon::Picture
                    };
                    recent.push(Recent {
                        title,
                        icon,
                        path: entry.path,
                        when: 0,
                        page: None,
                        gone: false,
                        kept: None,
                    });
                }
            }
        }
        if let Some(tag) = &self.label {
            recent.retain(|item| item.kept.is_none() && work.has_label(&item.path, tag));
        }
        recent.sort_by_key(|item| std::cmp::Reverse(item.when));
        let filter = query.trim().to_lowercase();
        if !filter.is_empty() {
            recent.retain(|item| {
                item.title.to_lowercase().contains(&filter)
                    || (item.kept.is_none()
                        && (item.path.to_string_lossy().to_lowercase().contains(&filter)
                            || work
                                .labels_for(&item.path)
                                .any(|label| label.to_lowercase().contains(&filter))))
            });
        }
        let end = RECENT.saturating_add(self.extra);
        self.remaining = recent.len().saturating_sub(end);
        recent.truncate(end);
    }

    pub(super) fn trailing(&self, item: &Recent, remove: HubRow) -> HubRow {
        if self.favorites {
            HubRow::Star(item.path.clone())
        } else {
            remove
        }
    }

    pub(super) fn label_strip(&mut self, ui: &mut Ui, rect: Rect, work: &WorkList, theme: &Theme) {
        let mut chosen = self
            .label
            .as_ref()
            .and_then(|tag| work.labels().iter().position(|l| l == tag))
            .map_or(0, |i| i + 1);
        let all = tr!("start-label-all");
        let choices = std::iter::once(&all)
            .chain(work.labels())
            .collect::<Vec<_>>();
        let w = if rect.width() > 480. {
            236.
        } else {
            rect.width()
        };
        let picker = Rect::from_min_size(rect.min, vec2(w, rect.height()));
        let mut input = ui.new_child(
            UiBuilder::new()
                .max_rect(picker)
                .id_salt("start-label-select"),
        );
        if dropdown("project-label", &mut chosen, &choices)
            .label(&tr!("start-label-filter"))
            .show_at(&mut input, picker, theme)
            .changed()
        {
            self.label = chosen
                .checked_sub(1)
                .and_then(|i| work.labels().get(i).cloned());
            self.extra = 0;
            ui.ctx().request_repaint();
        }
        if w < rect.width() {
            let hint = Rect::from_min_max(pos2(picker.right() + 12., rect.top()), rect.max);
            let mut label = ui.new_child(UiBuilder::new().max_rect(hint));
            label.centered_and_justified(|ui| ui.weak(tr!("start-label-hint")));
        }
    }
}

impl Shell {
    /// Last-frame bounds for the gallery controls, for keyboard, touch
    /// and scripted checks. None if the requested control isn't available.
    #[must_use]
    pub fn start_library_control(&self, control: &str) -> Option<Rect> {
        let state = &self.hub.library;
        match control {
            "favorites" => state.favorite_rect,
            "labels" => state.tags_rect,
            "more" => state.more_rect,
            "input" => state.field_rect,
            "save" => state.submit_rect,
            _ => None,
        }
    }

    pub(super) fn library_action(
        &mut self,
        ui: &Ui,
        theme: &Theme,
        item: &Recent,
        favorite: bool,
        at: Rect,
        overlay: bool,
    ) -> Option<HubRow> {
        let tags = self.hub.library.tags || self.hub.library.favorites;
        let (icon, label, act) = if tags {
            (
                Icon::Tag,
                tr!("start-label-edit"),
                HubRow::Labels(item.path.clone()),
            )
        } else {
            (
                Icon::Star,
                if favorite {
                    tr!("start-star-off")
                } else {
                    tr!("start-star-on")
                },
                HubRow::Star(item.path.clone()),
            )
        };
        self.hub_rows.push((act.clone(), at));
        if overlay {
            ui.painter()
                .rect_filled(at, theme.corner(Radius::Lg), theme.panel);
        }
        icon_button(("project-star", &item.path), icon, &label)
            .selected(!tags && favorite)
            .show_at(ui, at, theme)
            .clicked()
            .then_some(act)
    }
}
