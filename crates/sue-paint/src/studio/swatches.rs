//! Project colors have their own undo tree. The picture and story trees
//! own their fills, so undo on one canvas never reverses a color change
//! made from a different canvas.

use sue_core::{Arena, Color, ColorSpace, EntityId, NodeId, UndoStack};
use sue_wm::AppletContext;

use super::SuePaint;
use crate::dialogs::{ColorDialog, ColorTarget, Dialog};
use crate::doc::{self, swatches};
use crate::dock::Palette;

pub(super) const SAVE_KEY: &str = "sue.paint.project_colors";

pub(crate) struct ProjectColors {
    /// Only ids are cached. Swatch names, colors and order live in the arena.
    pub(crate) ids: Vec<EntityId>,
    pub(crate) selected: Option<EntityId>,
    pub(crate) showing: bool,
    pub(crate) reveal: Option<usize>,
    pub(crate) history: UndoStack<Arena>,
    loaded: bool,
    saved: Option<NodeId>,
    saving: Option<NodeId>,
}

impl Default for ProjectColors {
    fn default() -> Self {
        Self {
            ids: Vec::new(),
            selected: None,
            showing: false,
            reveal: None,
            history: UndoStack::new(),
            loaded: false,
            saved: Some(NodeId::ROOT),
            saving: None,
        }
    }
}

impl ProjectColors {
    fn refresh(&mut self, arena: &Arena) {
        self.ids = swatches::list(arena);
        self.loaded = true;
        self.selected = self
            .selected
            .filter(|id| self.ids.contains(id))
            .or_else(|| self.ids.first().copied());
        self.reveal = self
            .selected
            .and_then(|id| self.ids.iter().position(|&found| found == id));
    }

    pub(crate) fn load(&mut self, arena: &Arena) {
        if !self.loaded {
            self.refresh(arena);
        }
    }

    pub(super) fn replaced(&mut self, arena: &Arena, saved_project: bool) {
        *self = Self::default();
        self.refresh(arena);
        if !saved_project && !self.ids.is_empty() {
            self.saved = None;
        }
    }

    pub(super) fn start_save(&mut self) {
        self.saving = Some(self.history.cursor());
    }

    pub(super) fn finish_save(&mut self, success: bool) {
        if let Some(at) = self.saving.take()
            && success
        {
            self.saved = Some(at);
        }
    }

    pub(crate) fn dirty(&self) -> bool {
        self.saved != Some(self.history.cursor())
    }

    fn change(&mut self, cx: &mut AppletContext<'_>, edit: doc::Edit) -> bool {
        let arena = &mut cx.world.arena;
        match self.history.apply(arena, edit) {
            Ok(_) => {
                self.refresh(arena);
                true
            }
            Err(error) => {
                cx.fail(error.to_string());
                false
            }
        }
    }

    fn step(&mut self, cx: &mut AppletContext<'_>, redo: bool) {
        let arena = &mut cx.world.arena;
        let result = if redo {
            self.history.redo(arena)
        } else {
            self.history.undo(arena)
        };
        match result {
            Ok(true) => self.refresh(arena),
            Ok(false) => {}
            Err(error) => cx.fail(error.to_string()),
        }
    }
}

pub(crate) fn rgb(color: Color) -> [u8; 3] {
    crate::color::bytes(color.to_space(ColorSpace::Srgb).rgb)
}

fn named(name: &str, rgb: [u8; 3]) -> (String, Color) {
    let name = if name.trim().is_empty() {
        crate::color::hex(rgb)
    } else {
        name.to_owned()
    };
    (name, Color::srgb8(rgb[0], rgb[1], rgb[2]))
}

impl SuePaint {
    pub(crate) fn show_project_colors(&mut self, arena: &Arena, selected: Option<EntityId>) {
        self.project_colors.load(arena);
        if let Some(id) = selected
            && swatches::color(arena, id).is_some()
        {
            self.project_colors.selected = Some(id);
            self.project_colors.reveal = self
                .project_colors
                .ids
                .iter()
                .position(|&found| found == id);
        }
        self.project_colors.showing = true;
        self.set_menu = false;
        self.set_tab = 0;
        self.show_palette(Palette::ColorSet);
    }

    pub(crate) fn pick_project_color(&mut self, arena: &Arena, id: EntityId) {
        if let Some(value) = swatches::color(arena, id) {
            self.project_colors.selected = Some(id);
            self.set_drawing_color(rgb(value));
            self.transparent = false;
        }
    }

    fn add_project_colors(&mut self, cx: &mut AppletContext<'_>, command: &str) {
        let entries = if command == "color.project.add" {
            vec![named("", self.drawing_color())]
        } else {
            self.color_sets
                .load(crate::colorsets::folder(cx).as_deref());
            let selected = self.color_sets.picked();
            self.color_sets
                .cells()
                .iter()
                .enumerate()
                .filter(|(index, _)| {
                    command == "color.project.copy_set" || Some(*index) == selected
                })
                .filter_map(|(_, cell)| cell.as_ref())
                .map(|swatch| named(&swatch.name, swatch.rgb))
                .collect()
        };
        let Some((edit, ids)) = swatches::add(&cx.world.arena, &entries) else {
            cx.fail(tr!("project-color-pick-first"));
            return;
        };
        if self.project_colors.change(cx, edit) {
            self.show_project_colors(&cx.world.arena, ids.first().copied());
            cx.notify(tr!("project-colors-added", count = ids.len()));
        }
    }

    pub(crate) fn finish_project_color(
        &mut self,
        cx: &mut AppletContext<'_>,
        id: EntityId,
        revision: u64,
        change: impl FnOnce(&Arena, EntityId) -> Option<doc::Edit>,
    ) {
        let arena = &cx.world.arena;
        if !arena
            .get_by_id(id)
            .is_ok_and(|entity| entity.revision() == revision)
        {
            cx.fail(tr!("project-color-stale"));
            return;
        }
        if let Some(edit) = change(arena, id) {
            self.project_colors.change(cx, edit);
        }
    }

    pub(crate) fn recolor_project(
        &mut self,
        cx: &mut AppletContext<'_>,
        id: EntityId,
        revision: u64,
        [r, g, b]: [u8; 3],
    ) {
        self.finish_project_color(cx, id, revision, |arena, id| {
            let before = swatches::color(arena, id)?;
            let mut value = Color::srgb8(r, g, b).to_space(before.space);
            value.alpha = before.alpha;
            swatches::recolor(arena, id, value)
        });
    }

    pub(crate) fn project_color_action(&mut self, cx: &mut AppletContext<'_>, command: &str) {
        self.project_colors.load(&cx.world.arena);
        let selected = self.project_colors.selected;
        match command {
            "color.project.show" => self.show_project_colors(&cx.world.arena, None),
            "color.project.add" | "color.project.copy" | "color.project.copy_set" => {
                self.add_project_colors(cx, command);
            }
            "color.project.undo" | "color.project.redo" => {
                self.project_colors
                    .step(cx, command == "color.project.redo");
            }
            "color.project.link" | "color.project.unlink" => {
                let id = if command == "color.project.link" {
                    let Some(id) = selected else {
                        return;
                    };
                    Some(id)
                } else {
                    None
                };
                if let Some(layer) = self.layer()
                    && let Some(edit) = swatches::bind(&cx.world.arena, layer, id)
                {
                    Self::apply(cx, edit);
                }
            }
            "color.project.new_fill" => {
                if let (Some(page), Some(id)) = (self.picture(), selected)
                    && let Some((edit, layer)) =
                        swatches::new_fill(&cx.world.arena, page, self.layer(), id)
                    && Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.layer = Some(layer);
                    doc.picked.clear();
                    doc.mask_edit = false;
                    self.layer_palette.reveal = Some(layer);
                }
            }
            _ => {
                let arena = &cx.world.arena;
                let Some(id) = selected else {
                    return;
                };
                let Ok(entry) = arena.get_by_id(id) else {
                    return;
                };
                let Some(value) = swatches::color(arena, id) else {
                    return;
                };
                let revision = entry.revision();
                match command {
                    "color.project.use" => self.pick_project_color(arena, id),
                    "color.project.edit" => {
                        self.open_color_settings(ColorTarget::Project {
                            id,
                            revision,
                            initial: rgb(value),
                            uses: swatches::uses(arena, id),
                        });
                    }
                    "color.project.replace" => {
                        self.recolor_project(cx, id, revision, self.drawing_color());
                    }
                    "color.project.rename" => {
                        self.dialog = Some(Dialog::Color(ColorDialog::ProjectName(
                            id,
                            revision,
                            entry.name().to_owned(),
                        )));
                    }
                    "color.project.remove" => {
                        if let Some(edit) = swatches::remove(arena, id) {
                            self.project_colors.change(cx, edit);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}
