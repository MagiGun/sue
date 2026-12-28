//! Project colors have their own undo tree. The picture and story trees
//! own their fills, so undo on one canvas never reverses a color change
//! made from a different canvas.

use sue_core::{Arena, Color, ColorSpace, EntityId, NodeId, Rate, Time, UndoStack};
use sue_wm::AppletContext;

use super::SuePaint;
use crate::dialogs::{ColorDialog, ColorTarget, Dialog};
use crate::doc::swatches::animation::{self, ColorKey, Transition};
use crate::doc::{self, swatches};
use crate::dock::Palette;

pub(super) const SAVE_KEY: &str = "sue.paint.project_colors";

/// Only the in-progress color and picker choices belong to the panel.
/// Curves and saved looks belong to swatches in the project.
#[derive(Default)]
pub(crate) struct KeyEditor {
    pub(crate) showing: bool,
    pub(crate) looks: bool,
    pub(crate) draft: Option<KeyDraft>,
    pub(crate) target: u32,
    pub(crate) group: std::collections::HashSet<EntityId>,
    pub(crate) name: String,
    pub(crate) chosen: String,
    pub(crate) transition: Transition,
}

pub(crate) struct KeyDraft {
    pub(crate) id: EntityId,
    pub(crate) time: Time,
    pub(crate) revision: u64,
    pub(crate) value: ColorKey,
}

#[derive(Clone, Copy)]
pub(crate) struct ColorFrame {
    pub(crate) rate: Rate,
    pub(crate) frame: u32,
    pub(crate) length: u32,
}

impl ColorFrame {
    pub(crate) fn time(self) -> Time {
        Time::from_frames(i64::from(self.frame), self.rate)
    }

    pub(crate) fn key_warning(self, arena: &Arena, id: EntityId) -> Option<String> {
        animation::unsupported(arena, id, self.time()).then(|| {
            tr!(
                "swatch-time-protected",
                color = arena.get_by_id(id).map_or("", |e| e.name()),
                frame = self.frame + 1
            )
        })
    }

    /// A shared color may have keys on another picture's finer frame
    /// grid. Seek the first frame that actually shows such a key.
    pub(crate) fn at(self, time: Time) -> Option<u32> {
        let start = crate::anim::frame_index(time, self.rate);
        let index = start.saturating_add(i64::from(Time::from_frames(start, self.rate) < time));
        u32::try_from(index).ok().filter(|&i| i < self.length)
    }

    pub(crate) fn neighbor(self, arena: &Arena, id: EntityId, next: bool) -> Option<u32> {
        let mut frames = animation::times(arena, id).filter_map(|time| self.at(time));
        if next {
            frames.find(|&i| i > self.frame)
        } else {
            frames.rfind(|&i| i < self.frame)
        }
    }
}

pub(crate) struct ProjectColors {
    /// Only ids are cached. Swatch names, colors and order live in the arena.
    pub(crate) ids: Vec<EntityId>,
    pub(crate) selected: Option<EntityId>,
    pub(crate) showing: bool,
    pub(crate) reveal: Option<usize>,
    pub(crate) history: UndoStack<Arena>,
    pub(crate) keys: KeyEditor,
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
            keys: KeyEditor::default(),
            loaded: false,
            saved: Some(NodeId::ROOT),
            saving: None,
        }
    }
}

impl ProjectColors {
    fn refresh(&mut self, arena: &Arena) {
        self.ids = swatches::list(arena);
        self.keys
            .group
            .retain(|id| swatches::color(arena, *id).is_some());
        self.keys.draft = None;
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

    pub(crate) fn has_entries(&self, arena: &Arena) -> bool {
        if self.loaded {
            !self.ids.is_empty()
        } else {
            arena.with_class(swatches::PALETTE).next().is_some()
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

    pub(super) fn apply(&mut self, arena: &mut Arena, edit: doc::Edit) -> Result<(), String> {
        self.history.apply(arena, edit).map_err(|e| e.to_string())?;
        self.refresh(arena);
        Ok(())
    }

    pub(crate) fn change(&mut self, cx: &mut AppletContext<'_>, edit: doc::Edit) -> bool {
        match self.apply(&mut cx.world.arena, edit) {
            Ok(()) => true,
            Err(error) => {
                cx.fail(error);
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
    pub(crate) fn show_color_keys(&mut self, arena: &Arena, selected: Option<EntityId>) {
        self.show_project_colors(arena, selected);
        let keys = &mut self.project_colors.keys;
        keys.showing = true;
        keys.looks = false;
        keys.draft = None;
    }

    pub(crate) fn project_frame(&self, arena: &Arena) -> Option<ColorFrame> {
        let doc = self.doc()?;
        let rate = crate::anim::timeline(arena, doc.picture)?.rate;
        let length = crate::anim::length(arena, doc.picture);
        Some(ColorFrame {
            rate,
            frame: doc.frame.min(length.saturating_sub(1)),
            length,
        })
    }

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
        self.project_colors.keys.showing = false;
        self.set_menu = false;
        self.set_tab = 0;
        self.show_palette(Palette::ColorSet);
    }

    pub(crate) fn pick_project_color(&mut self, arena: &Arena, id: EntityId) {
        if let Some(value) = self
            .project_frame(arena)
            .and_then(|at| animation::sample(arena, id, at.time()))
            .or_else(|| swatches::color(arena, id))
        {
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
            "color.project.animate" => {
                self.show_color_keys(&cx.world.arena, selected);
            }
            "color.project.key"
            | "color.project.unkey"
            | "color.project.previous_key"
            | "color.project.next_key" => {
                let arena = &cx.world.arena;
                let (Some(id), Some(at)) = (selected, self.project_frame(arena)) else {
                    return;
                };
                let edit = match command {
                    "color.project.key" => {
                        if let Some(message) = at.key_warning(arena, id) {
                            cx.fail(message);
                            return;
                        }
                        let [r, g, b] = self.drawing_color();
                        let mut color = Color::srgb8(r, g, b);
                        let current = animation::exact(arena, id, at.time());
                        color.alpha =
                            animation::sample(arena, id, at.time()).map_or(1., |c| c.alpha);
                        animation::put(
                            arena,
                            id,
                            at.time(),
                            ColorKey {
                                color,
                                transition: current.map_or(Transition::Hold, |key| key.transition),
                            },
                        )
                    }
                    "color.project.unkey" => animation::remove(arena, id, at.time()),
                    _ => {
                        if let Some(frame) =
                            at.neighbor(arena, id, command == "color.project.next_key")
                        {
                            self.go_to_frame(arena, i64::from(frame));
                        }
                        return;
                    }
                };
                if let Some(edit) = edit {
                    self.project_colors.change(cx, edit);
                }
            }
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
                    && let Some(edit) = swatches::bind_at(
                        &cx.world.arena,
                        layer,
                        id,
                        self.project_frame(&cx.world.arena).map(ColorFrame::time),
                    )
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
