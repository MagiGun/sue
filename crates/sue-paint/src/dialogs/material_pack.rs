//! Inspect shared materials before changing this profile. Only the review
//! dialog owns decoded previews. Save requests keep the ordered entries, so
//! dismissing a platform file picker does not keep packed PNGs in memory.

use super::{Dialog, Outcome, note};
use crate::materials::{
    self,
    pack::{self, Decision, Item, Pack},
};
use crate::studio::{SuePaint, me_id};
use egui::{Rect, TextureHandle, Ui};
use std::path::Path;
use sue_wm::{
    AppletContext, FilePick, FileType, ShellRequest, Theme,
    ui::{self, Space},
};

#[derive(Clone)]
pub(crate) struct Review {
    pack: Pack,
    selected: Vec<bool>,
    previews: Vec<Option<TextureHandle>>,
    show_tags: Vec<bool>,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Review")
            .field("count", &self.selected.len())
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(pack: Pack) -> Self {
        let count = pack.items().len();
        // Combining tags or favorites with an existing entry is opt-in.
        let selected = pack
            .items()
            .iter()
            .map(|item| checked_by_default(&item.decision))
            .collect();
        Self {
            pack,
            selected,
            previews: vec![None; count],
            show_tags: vec![false; count],
        }
    }

    pub(super) fn has_selection(&self) -> bool {
        self.selected.contains(&true)
    }

    fn indices(&self) -> Vec<usize> {
        self.selected
            .iter()
            .enumerate()
            .filter_map(|(i, on)| on.then_some(i))
            .collect()
    }

    pub(super) fn body(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let available = self
            .pack
            .items()
            .iter()
            .filter(|entry| entry.selectable())
            .count();
        let count = self.indices().len();
        if available > 0 {
            let all = count == available;
            let title = tr!("pack-select-all", count = count, total = available);
            if ui::checkbox("pack-select-all", &title, all)
                .show(ui, theme)
                .clicked()
            {
                for (selected, item) in self.selected.iter_mut().zip(self.pack.items()) {
                    *selected = !all && item.selectable();
                }
            }
        } else {
            note(ui, &tr!("pack-no-changes"), theme);
        }
        let gap = theme.space(Space::P8);
        let side = theme.space(Space::P48);
        let mut loaded = false;
        for (index, item) in self.pack.items().iter().enumerate() {
            ui.add_space(gap);
            let width = ui.available_width();
            ui.horizontal_top(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
                if ui.is_rect_visible(rect) {
                    let slot = &mut self.previews[index];
                    if slot.is_none() {
                        if loaded {
                            ui.ctx().request_repaint();
                        } else if let Some(image) = item.thumbnail() {
                            *slot = Some(ui.ctx().load_texture(
                                format!("pack-{index}"),
                                image,
                                egui::TextureOptions::LINEAR,
                            ));
                            loaded = true;
                        }
                    }
                    if let Some(handle) = slot {
                        let size = handle.size_vec2();
                        let image =
                            Rect::from_center_size(rect.center(), size * (side / size.max_elem()));
                        ui.painter().image(
                            handle.id(),
                            image,
                            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                            crate::panels::run_button::UNTINTED,
                        );
                    }
                }
                ui.vertical(|ui| {
                    ui.set_max_width((width - side - ui.spacing().item_spacing.x).max(side));
                    let label = if item.kind == materials::PATTERN {
                        crate::localize(&item.name)
                    } else {
                        item.name.clone()
                    };
                    let check = ui::checkbox(("pack-entry", index), &label, self.selected[index])
                        .enabled(item.selectable())
                        .show(ui, theme);
                    if check.clicked() {
                        self.selected[index] = !self.selected[index];
                    }
                    let change = match &item.decision {
                        Decision::Add => tr!("pack-new"),
                        Decision::Rename(name) => tr!("pack-rename", name = name.clone()),
                        Decision::Merge => tr!("pack-merge"),
                        Decision::Duplicate => tr!("pack-duplicate"),
                        Decision::Unsupported => tr!("pack-unsupported"),
                    };
                    note(ui, &change, theme);
                    if let Some(name) = &item.local_name {
                        note(ui, &tr!("pack-local-match", name = name.clone()), theme);
                    }
                    note(ui, &description(item), theme);
                    if !item.tags.is_empty() {
                        let expanded = &mut self.show_tags[index];
                        if item.tags.len() > 3 {
                            let label = if *expanded {
                                tr!("pack-hide-tags")
                            } else {
                                tr!("pack-view-tags", count = item.tags.len())
                            };
                            if ui::button(("pack-tags", index), &label)
                                .show(ui, theme)
                                .clicked()
                            {
                                *expanded = !*expanded;
                            }
                        }
                        if *expanded || item.tags.len() <= 3 {
                            note(ui, &tr!("pack-tags", value = item.tags.join(", ")), theme);
                        }
                    }
                });
            });
        }
        Outcome::Open
    }
}

pub(super) fn review_removal(
    ui: &mut Ui,
    theme: &Theme,
    review: &materials::removal::Removal,
) -> Outcome {
    note(
        ui,
        &tr!("material-delete-confirm", count = review.entries.len()),
        theme,
    );
    for label in &review.labels {
        note(ui, label, theme);
    }
    Outcome::Open
}

fn checked_by_default(decision: &Decision) -> bool {
    matches!(decision, Decision::Add | Decision::Rename(_))
}

fn description(item: &Item) -> String {
    let kind = if item.paper {
        tr!("pack-paper")
    } else if item.kind == materials::PATTERN {
        tr!("pack-pattern")
    } else if item.kind == materials::TIP {
        tr!("brush-tip")
    } else {
        tr!("pack-image")
    };
    let mut parts = vec![kind];
    if item.paper {
        parts.push(if item.kind == materials::TIP {
            tr!("brush-tip")
        } else {
            tr!("pack-image")
        });
    }
    if (item.scale - 1.0).abs() >= 0.0001 {
        parts.push(format!("{}%", (item.scale * 100.0).round()));
    }
    if item.top {
        parts.push(tr!("material-order-top"));
    }
    let [width, height] = item.size;
    if width != 0 && height != 0 {
        parts.push(tr!("pack-size", width = width, height = height));
    }
    if item.tile {
        parts.push(tr!("pack-tile"));
    }
    if item.favorite {
        parts.push(tr!("material-favorite"));
    }
    parts.join(" / ")
}

impl SuePaint {
    pub(crate) fn review_material_removal(&mut self, cx: &mut AppletContext<'_>) {
        if self.dialog.is_some() || !self.material_picked_removable() {
            return;
        }
        let entries = self.picked_entries(cx);
        if entries.len() != self.extras.material.picked.len() {
            return cx.fail(tr!("material-pick-again"));
        }
        match materials::removal::Removal::review(entries, &self.material_kinds) {
            Ok(review) => self.dialog = Some(Dialog::RemoveMaterials(review)),
            Err(error) => cx.fail(error),
        }
    }

    pub(crate) fn choose_material_pack(cx: &mut AppletContext<'_>) {
        let pick = FilePick::open(Some(me_id()), "material-import", &tr!("pack-import"))
            .extensions(&[pack::EXTENSION]);
        cx.request(ShellRequest::PickFile(pick));
    }

    pub(crate) fn review_material_pack(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if self.dialog.is_some() {
            return cx.fail(tr!("pack-close-dialog"));
        }
        let folder = materials::location(cx);
        let result = pack::read(path).and_then(|bytes| {
            let library = self.hub.library(&self.material_kinds, folder);
            pack::inspect(&bytes, library)
        });
        match result {
            Ok(package) => self.dialog = Some(Dialog::MaterialPack(Box::new(Review::new(package)))),
            Err(message) => cx.fail(message),
        }
    }

    pub(super) fn install_material_pack(&mut self, cx: &mut AppletContext<'_>, review: &Review) {
        let indices = review.indices();
        if indices.is_empty() {
            return;
        }
        let library = self
            .hub
            .library(&self.material_kinds, materials::location(cx));
        match review.pack.install(library, &indices) {
            Ok(done) => {
                if !done.ids.is_empty() {
                    let view = &mut self.extras.material;
                    view.search.clear();
                    view.folder = crate::hub::Node::All;
                    view.tags = None;
                    view.multiple = false;
                    view.reveal = done.ids.first().copied();
                    let entries = library.entries();
                    view.picked = done
                        .ids
                        .iter()
                        .filter_map(|&id| entries.iter().find(|entry| entry.id == id))
                        .map(|entry| entry.material.key())
                        .collect();
                    self.material_pick = None;
                    self.material_kind = 0;
                }
                cx.notify(tr!(
                    "pack-installed",
                    added = done.added,
                    merged = done.merged,
                    skipped = done.skipped
                ));
            }
            Err(message) => cx.fail(message),
        }
    }

    pub(crate) fn export_material_pack(&mut self, cx: &mut AppletContext<'_>) {
        let entries = self.picked_entries(cx);
        if entries.is_empty() || entries.len() != self.extras.material.picked.len() {
            return cx.fail(tr!("pack-select-items"));
        }
        if let Some(entry) = entries.iter().find(|item| !pack::supported(item)) {
            return cx.fail(tr!("pack-cannot-share", name = entry.material.name.clone()));
        }
        if entries.len() > pack::MAX_ENTRIES {
            return cx.fail(tr!("pack-too-many", limit = pack::MAX_ENTRIES));
        }
        self.extras.material.export = entries;
        let name = format!("{}.{}", tr!("pack-name"), pack::EXTENSION);
        let pick = FilePick::save(Some(me_id()), "material-export", &tr!("pack-export"), &name)
            .types(vec![FileType::new(&tr!("pack-kind"), &[pack::EXTENSION])]);
        cx.request(ShellRequest::PickFile(pick));
    }

    pub(crate) fn write_material_pack(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let entries = std::mem::take(&mut self.extras.material.export);
        if entries.is_empty() {
            return;
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(pack::EXTENSION))
        {
            return cx.fail(tr!("pack-extension"));
        }
        let bytes = match pack::export(&entries) {
            Ok(bytes) => bytes,
            Err(message) => return cx.fail(message),
        };
        match sue_platform::fs::write_new(path, &bytes) {
            Ok(()) => cx.saved(path, tr!("kib", value = bytes.len().div_ceil(1024))),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                cx.fail(tr!("pack-exists"))
            }
            Err(error) => cx.fail(tr!("pack-write", error = crate::why(&error))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adding_materials_never_switches_on_changes_to_existing_library_entries() {
        assert!(checked_by_default(&Decision::Add));
        assert!(checked_by_default(&Decision::Rename("Ink 2".to_owned())));
        for decision in [Decision::Merge, Decision::Duplicate, Decision::Unsupported] {
            assert!(!checked_by_default(&decision));
        }
    }
}
