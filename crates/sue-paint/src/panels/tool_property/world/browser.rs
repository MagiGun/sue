//! Search the world without changing selection, visibility or document
//! order. Large scenes shape text only for the rows on screen.
use super::WorldTools;
use crate::{
    anim, figure,
    three::{self, world},
};
use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_wm::{
    Theme,
    icons::Icon,
    ui::{self, Density, ListRow, ScrollView},
};

#[derive(Default, Debug)]
pub(super) struct Browser {
    camera: Option<EntityId>,
    open: bool,
    filter: usize,
    text: String,
    revision: Option<u64>,
    rows: Vec<Row>,
    visible: Vec<usize>,
}

#[derive(Debug)]
struct Row {
    id: EntityId,
    name: String,
    key: String,
    kind: Kind,
    parent: Option<String>,
    linked: bool,
    keyed: bool,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Kind {
    Plane,
    Text,
    Vector,
    Folder,
    Animation,
    Figure,
    Model,
}
impl Kind {
    pub(super) fn of(arena: &Arena, id: EntityId) -> Self {
        if anim::is_animation_folder(arena, id) {
            Self::Animation
        } else if crate::doc::is_folder(arena, id) {
            Self::Folder
        } else if crate::vector::is_vector(arena, id) {
            Self::Vector
        } else if arena
            .get_by_id(id)
            .is_ok_and(|e| e.class() == crate::doc::TEXT)
        {
            Self::Text
        } else if figure::of_layer(arena, id).is_some() {
            Self::Figure
        } else if three::is_3d(arena, id) {
            Self::Model
        } else {
            Self::Plane
        }
    }
    fn label(self) -> String {
        match self {
            Self::Plane => tr!("world-browser-plane"),
            Self::Text => tr!("text"),
            Self::Vector => tr!("vector-layer"),
            Self::Folder => tr!("layer-folder"),
            Self::Animation => tr!("world-browser-cels"),
            Self::Figure => tr!("drawing-figure"),
            Self::Model => tr!("world-browser-model"),
        }
    }
    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Plane => Icon::Draw,
            Self::Text => Icon::ToolText,
            Self::Vector => Icon::ToolCorrectLine,
            Self::Folder => Icon::Folder,
            Self::Animation => Icon::AnimationFolder,
            Self::Model | Self::Figure => Icon::Cube,
        }
    }
}

impl Browser {
    fn matches(row: &Row, filter: usize, words: &[&str]) -> bool {
        let fits = match filter {
            1 => !matches!(row.kind, Kind::Model | Kind::Figure),
            2 => row.kind == Kind::Animation,
            3 => row.kind == Kind::Figure,
            4 => row.kind == Kind::Model,
            5 => row.linked,
            6 => row.keyed,
            _ => true,
        };
        fits && words.iter().all(|word| row.key.contains(word))
    }

    fn refresh(&mut self, arena: &Arena, ids: &[EntityId], changed: bool) {
        let fresh = self.revision == Some(arena.revision())
            && self.rows.iter().map(|r| r.id).eq(ids.iter().copied());
        if fresh && !changed {
            return;
        }
        if !fresh {
            self.rows = ids
                .iter()
                .filter_map(|&id| {
                    let name = arena.get_by_id(id).ok()?.name().to_owned();
                    let parent = world::parent(arena, id)
                        .and_then(|p| arena.get_by_id(p.member).ok())
                        .map(|e| e.name().to_owned());
                    let key =
                        format!("{} {}", name, parent.as_deref().unwrap_or("")).to_lowercase();
                    Some(Row {
                        id,
                        name,
                        key,
                        kind: Kind::of(arena, id),
                        parent,
                        linked: world::has_parent(arena, id),
                        keyed: anim::motion::placement_keyed(arena, id),
                    })
                })
                .collect();
            self.revision = Some(arena.revision());
        }
        let needle = self.text.to_lowercase();
        let words: Vec<_> = needle.split_whitespace().collect();
        self.visible.clear();
        self.visible.extend(
            self.rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| Self::matches(r, self.filter, &words).then_some(i)),
        );
    }
}

impl WorldTools {
    pub(super) fn browse(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        camera: EntityId,
        members: &[EntityId],
    ) {
        if self.browser.camera != Some(camera) {
            self.browser = Browser {
                camera: Some(camera),
                ..Default::default()
            };
        }
        let b = &mut self.browser;
        if ui::toggle_button("find-in-world", &tr!("world-browser"), b.open)
            .full_width()
            .icon(Icon::Search)
            .hint(&tr!("world-browser-help"))
            .show(ui, theme)
            .clicked()
        {
            b.open = !b.open;
        }
        if !b.open {
            return;
        }
        let placeholder = tr!("world-browser-text");
        let field = ui::search_field("find-text", &mut b.text)
            .label(&placeholder)
            .hint(&placeholder)
            .width(ui.available_width())
            .show(ui, theme);
        let old = b.filter;
        let filters = [
            tr!("world-browser-all"),
            tr!("world-browser-planes"),
            tr!("world-browser-cels"),
            tr!("world-browser-figures"),
            tr!("world-browser-models"),
            tr!("world-browser-children"),
            tr!("world-browser-keyed"),
        ];
        ui::input::dropdown_wheel_on_focus(ui, |ui| {
            ui::dropdown("find-filter", &mut b.filter, &filters)
                .label(&tr!("world-browser-group"))
                .width(ui.available_width())
                .show(ui, theme)
        });
        let changed = field.changed() || old != b.filter;
        b.refresh(arena, members, changed);
        if b.visible.is_empty() {
            crate::dialogs::note(ui, &tr!("world-browser-empty"), theme);
            return;
        }
        let height = ListRow::height(theme, Density::of(ui), true);
        let mut choose = None;
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter && b.visible.len() == 1 {
            choose = Some(b.rows[b.visible[0]].id);
        }
        ScrollView::vertical("world-rows")
            .max_height(4. * height)
            .min_scrolled_height(0.)
            .on(theme.panel)
            .show_rows(ui, theme, height, b.visible.len(), |ui, range| {
                if changed {
                    let top =
                        ui.next_widget_position() - egui::Vec2::Y * height * (range.start as f32);
                    ui.scroll_to_rect(
                        egui::Rect::from_min_size(top, egui::vec2(ui.available_width(), height)),
                        Some(egui::Align::Min),
                    );
                }
                for i in range {
                    let row = &b.rows[b.visible[i]];
                    let mut detail = row.kind.label();
                    if let Some(parent) = &row.parent {
                        detail.push_str(" / ");
                        detail.push_str(parent);
                    }
                    let mut item = ListRow::new(("world-row", row.id), &row.name)
                        .selected(self.selected == Some(row.id))
                        .icon(row.kind.icon())
                        .detail(&detail);
                    let marked = tr!("world-browser-keys");
                    if row.keyed {
                        item = item.note(&marked);
                    }
                    let result = item.show(ui, theme);
                    if result.response.clicked() {
                        choose = Some(row.id);
                    }
                }
            });
        if let Some(id) = choose {
            if self.selected != Some(id) {
                self.draft = None;
            }
            self.selected = Some(id);
            b.open = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn world_browser_matches_parent_and_child_terms_without_changing_selection() {
        let row = Row {
            id: EntityId::new(),
            name: "Star".into(),
            parent: Some("Aya".into()),
            kind: Kind::Animation,
            linked: true,
            keyed: false,
            key: "star aya".into(),
        };
        for group in [0, 1, 2, 5] {
            assert!(Browser::matches(&row, group, &["aya", "star"]));
        }
        for group in [3, 4, 6] {
            assert!(!Browser::matches(&row, group, &["star"]));
        }
        assert!(!Browser::matches(&row, 0, &["star", "sword"]));
    }
}
