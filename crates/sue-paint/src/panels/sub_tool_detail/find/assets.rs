//! Finder results which refer to project entities, a material library
//! entry, a registered tip shape or a personal or project color.

use std::collections::HashMap;

use sue_core::{Arena, EntityId};
use sue_model::picture;
use sue_wm::AppletContext;
use sue_wm::icons::Icon;

use super::{Entry, Scope, Target};
use crate::commands::subtool;
use crate::dock::Palette;
use crate::panels::{material, search_layer::SearchLayer};
use crate::studio::SuePaint;
use crate::tools::{SubTool, Tool};
use crate::{brush, colorsets, doc, materials};

#[derive(Debug)]
pub(super) enum Asset {
    Artwork {
        canvas: EntityId,
        layer: Option<EntityId>,
    },
    Material(EntityId),
    ProjectColor(EntityId),
    Stamp {
        shape: u32,
        brush: Option<(usize, usize)>,
    },
    Color {
        set: usize,
        cell: usize,
        rgb: [u8; 3],
    },
}

impl Asset {
    pub(super) fn scope(&self) -> Scope {
        match self {
            Self::Artwork { .. } => Scope::Artwork,
            Self::Material(_) => Scope::Materials,
            Self::Stamp { .. } => Scope::Stamps,
            Self::ProjectColor(_) | Self::Color { .. } => Scope::Colors,
        }
    }
}

impl Entry {
    fn asset(target: Asset, title: String, detail: String, icon: Icon, aliases: &str) -> Self {
        Self {
            words: format!("{title} {detail} {aliases}").to_lowercase(),
            target: Target::Asset(target),
            keys: None,
            title,
            detail,
            icon,
        }
    }
}

fn artwork(entries: &mut Vec<Entry>, arena: &Arena) {
    let action = tr!("find-asset-canvas");
    let category = tr!("find-asset-artwork");
    for (_, entity) in arena
        .iter()
        .filter(|(_, entity)| picture::is_picture(entity))
    {
        let canvas = entity.id();
        let story = crate::story::story_of(arena, canvas)
            .and_then(|id| arena.get_by_id(id).ok())
            .map_or("", sue_core::Entity::name);
        let detail = if story.is_empty() {
            action.clone()
        } else {
            format!("{action} / {story}")
        };
        entries.push(Entry::asset(
            Asset::Artwork {
                canvas,
                layer: None,
            },
            entity.name().to_owned(),
            detail,
            Icon::Picture,
            &category,
        ));
        let context = tr!("find-asset-layer", canvas = entity.name());
        let aliases = format!("{category} {story}");
        for id in picture::layers(arena, canvas).into_iter().rev() {
            let Ok(layer) = arena.get_by_id(id) else {
                continue;
            };
            let mut path = context.clone();
            for folder in doc::folders_around(arena, id).into_iter().rev() {
                if let Ok(folder) = arena.get_by_id(folder) {
                    path.push_str(" / ");
                    path.push_str(folder.name());
                }
            }
            entries.push(Entry::asset(
                Asset::Artwork {
                    canvas,
                    layer: Some(id),
                },
                layer.name().to_owned(),
                path,
                Icon::Layers,
                &aliases,
            ));
        }
    }
}

fn project_colors(entries: &mut Vec<Entry>, arena: &Arena) {
    let category = tr!("project-colors");
    for id in doc::swatches::list(arena) {
        let (Ok(entity), Some(value)) = (arena.get_by_id(id), doc::swatches::color(arena, id))
        else {
            continue;
        };
        let hex = crate::color::hex(crate::studio::swatches::rgb(value));
        entries.push(Entry::asset(
            Asset::ProjectColor(id),
            entity.name().to_owned(),
            tr!("find-asset-color", set = category, hex = hex),
            Icon::PaletteColorSet,
            &category,
        ));
    }
}

fn swatches(entries: &mut Vec<Entry>, sets: &[colorsets::ColorSet]) {
    let category = tr!("find-asset-colors");
    for (set, palette) in sets.iter().enumerate() {
        for (cell, swatch) in palette.cells.iter().enumerate() {
            let Some(swatch) = swatch else { continue };
            let rgb = swatch.rgb;
            let hex = crate::color::hex(rgb);
            let title = if swatch.name.is_empty() {
                hex.clone()
            } else {
                swatch.name.clone()
            };
            entries.push(Entry::asset(
                Asset::Color { set, cell, rgb },
                title,
                tr!("find-asset-color", set = palette.name, hex = hex),
                Icon::PaletteColorSet,
                &category,
            ));
        }
    }
}

/// Only a brush which lays this shape alone can stand in for a stamp.
fn stamp_shape(sub: &SubTool) -> Option<u32> {
    if !sub.tool.paints() || sub.tip.eraser || matches!(sub.tool, Tool::Eraser | Tool::Figure) {
        return None;
    }
    if let Some(rows) = &sub.brush_rows.preset
        && !rows.tips.is_empty()
    {
        return (rows.tips.len() == 1).then_some(rows.tips[0]);
    }
    (sub.tip.shape != 0 && sub.tip.shape_count <= 1).then_some(sub.tip.shape)
}

impl SuePaint {
    pub(super) fn asset_entries(&mut self, entries: &mut Vec<Entry>, cx: &AppletContext<'_>) {
        artwork(entries, &cx.world.arena);
        let mut library = self.material_entries(cx);
        // Give favorites and recent items precedence among equally good
        // matches without burying an exact name under a matching tag.
        library.sort_by_key(|item| std::cmp::Reverse((item.favorite, item.used)));
        self.stamp_entries(entries, &library);
        material_entries(entries, &self.material_kinds, &library);
        self.color_sets.load(colorsets::folder(cx).as_deref());
        project_colors(entries, &cx.world.arena);
        swatches(entries, &self.color_sets.sets);
    }

    fn stamp_entries(&self, entries: &mut Vec<Entry>, library: &[materials::Entry]) {
        let mut brushes = HashMap::new();
        for (slot, tool) in self.toolbox.slots().iter().enumerate() {
            for (index, sub) in tool.subs().iter().enumerate() {
                if let Some(shape) = stamp_shape(sub) {
                    brushes.entry(shape).or_insert((slot, index));
                }
            }
        }
        let tags: HashMap<_, _> = library
            .iter()
            .filter(|item| item.material.kind == materials::TIP)
            .map(|item| (item.material.name.as_str(), item.tags.join(", ")))
            .collect();
        let category = format!("{} {}", tr!("find-asset-stamps"), tr!("brush-tips"));
        let create = tr!("find-asset-new-stamp");
        let pick = tr!("find-asset-use-stamp");
        for (shape, name) in brush::shapes() {
            let brush = brushes.get(&shape).copied();
            let mut detail = match brush {
                Some((slot, index)) => {
                    let sub = &self.toolbox.slots()[slot].subs()[index];
                    format!("{pick} / {}", crate::localize(&sub.name))
                }
                None => create.clone(),
            };
            if let Some(tags) = tags.get(name.as_str()).filter(|tags| !tags.is_empty()) {
                detail.push_str(" / ");
                detail.push_str(tags);
            }
            entries.push(Entry::asset(
                Asset::Stamp { shape, brush },
                crate::localize(&name),
                detail,
                Icon::MaterialBrushTip,
                &format!("{category} {name}"),
            ));
        }
    }

    pub(super) fn open_found_asset(
        &mut self,
        asset: Asset,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        match asset {
            Asset::Artwork { canvas, layer } => {
                return self.open_found_artwork(&cx.world.arena, canvas, layer);
            }
            Asset::Material(id) => {
                let folder = materials::location(cx);
                let library = self.hub.library(&self.material_kinds, folder);
                let Some(material) = library.material(id) else {
                    return false;
                };
                if let materials::Source::File(path) = &material.source
                    && !sue_platform::fs::is_file(path)
                {
                    self.hub.materials_changed();
                    return false;
                }
                let view = &mut self.extras.material;
                view.folder = crate::hub::Node::Kind(material.kind.clone());
                view.picked = vec![material.key()];
                view.tags = None;
                view.search.clear();
                view.reveal = Some(id);
                self.material_kind = 0;
                self.material_pick = None;
                self.show_search_result(Palette::Material);
            }
            Asset::ProjectColor(id) => {
                let arena = &cx.world.arena;
                if doc::swatches::color(arena, id).is_none() {
                    return false;
                }
                self.show_project_colors(arena, Some(id));
                self.pick_project_color(arena, id);
                self.show_search_result(Palette::ColorSet);
            }
            Asset::Color { set, cell, rgb } => {
                if !self.pick_found_color(set, cell, rgb, cx) {
                    return false;
                }
                self.show_search_result(Palette::ColorSet);
            }
            Asset::Stamp { shape, brush } => {
                if !self.pick_found_stamp(shape, brush) {
                    return false;
                }
                self.follow_found_sub_tool(ctx);
                self.show_search_result(Palette::SubTool);
            }
        }
        true
    }

    fn open_found_artwork(
        &mut self,
        arena: &Arena,
        canvas: EntityId,
        layer: Option<EntityId>,
    ) -> bool {
        if !arena.get_by_id(canvas).is_ok_and(picture::is_picture) {
            return false;
        }
        let Some(layer) = layer else {
            self.activate(arena, canvas);
            return true;
        };
        let Ok(entity) = arena.get_by_id(layer) else {
            return false;
        };
        if picture::picture_of(arena, layer) != Some(canvas) {
            return false;
        }
        self.activate(arena, canvas);
        let Some(doc) = self.doc_mut() else {
            return false;
        };
        doc.layer = Some(layer);
        doc.mask_edit = false;
        doc.picked.clear();
        // A search in the Layer palette can show a layer in a closed
        // folder without recording a document edit to open the folder.
        let filter = &mut self.layer_palette.search;
        if filter
            .as_ref()
            .is_some_and(|search| !search.matches(arena, layer))
            || doc::folders_around(arena, layer)
                .into_iter()
                .any(|folder| !doc::is_open(arena, folder))
        {
            *filter = Some(SearchLayer {
                text: entity.name().to_owned(),
                kind: 0,
            });
        }
        self.layer_tab = 0;
        self.layer_palette.reveal = Some(layer);
        self.show_search_result(Palette::Layer);
        true
    }

    fn pick_found_stamp(&mut self, shape: u32, existing: Option<(usize, usize)>) -> bool {
        let Some(tip_shape) = brush::shape(shape) else {
            return false;
        };
        if let Some((slot, index)) = existing {
            if self
                .toolbox
                .slots()
                .get(slot)
                .and_then(|entry| entry.subs().get(index))
                .and_then(stamp_shape)
                != Some(shape)
            {
                return false;
            }
            subtool::pick(&mut self.toolbox, slot, index);
            return true;
        }
        // The result explicitly says it creates a brush. Reuse the new
        // brush on later searches, leaving the existing brush untouched.
        let mut name = tip_shape.name.clone();
        let mut suffix = 2;
        while self
            .toolbox
            .slots()
            .iter()
            .flat_map(|slot| slot.subs())
            .any(|sub| sub.tool == Tool::Brush && sub.name == name)
        {
            name = format!("{} {suffix}", tip_shape.name);
            suffix += 1;
        }
        let tip = brush::Tip {
            size: (tip_shape.side as f32).clamp(8.0, 200.0),
            shape,
            spacing: 1.0,
            keep_colors: tip_shape.colors.is_some() || tip_shape.opaque_rgba.is_some(),
            ..brush::Tip::default()
        };
        self.toolbox
            .add_sub(SubTool::new(Tool::Brush, &name, 0, tip));
        true
    }
}

fn material_entries(
    entries: &mut Vec<Entry>,
    kinds: &materials::MaterialKinds,
    library: &[materials::Entry],
) {
    let category = tr!("find-asset-materials");
    let built_in = tr!("find-asset-built-in");
    let local = tr!("find-asset-local");
    let favorite = tr!("material-favorites");
    let recent = tr!("material-recent");
    for item in library {
        let material = &item.material;
        let Some(kind) = kinds.get(&material.kind) else {
            continue;
        };
        let title = crate::localize(&material.name);
        let source = if material.removable() {
            &local
        } else {
            &built_in
        };
        let mut detail = tr!(
            "find-asset-material",
            kind = crate::localize(&kind.name),
            source = source
        );
        if !item.tags.is_empty() {
            detail.push_str(" / ");
            detail.push_str(&item.tags.join(", "));
        }
        let mut words = material::search_words(item, &title);
        for label in [&category, &kind.name, &detail] {
            words.push(' ');
            words.push_str(&label.to_lowercase());
        }
        if item.favorite {
            words.push(' ');
            words.push_str(&favorite.to_lowercase());
        }
        if item.used > 0 {
            words.push(' ');
            words.push_str(&recent.to_lowercase());
        }
        entries.push(Entry {
            title,
            detail,
            words,
            icon: material::kind_icon(&material.kind),
            keys: if item.favorite {
                Some(tr!("material-favorite"))
            } else {
                None
            },
            target: Target::Asset(Asset::Material(item.id)),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::matches;
    use super::*;

    #[test]
    fn finder_project_colors_use_their_own_ids_and_match_hex() {
        use sue_core::{Color, ReversibleTransaction};
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut arena = Arena::new();
        let value = Color::srgb8(12, 222, 240);
        let (mut add, ids) = doc::swatches::add(
            &arena,
            &[("Lagoon".to_owned(), value), ("Ice".to_owned(), value)],
        )
        .unwrap();
        add.apply(&mut arena).unwrap();
        let mut entries = Vec::new();
        project_colors(&mut entries, &arena);
        assert_eq!(matches(&entries, "project lagoon", Scope::Colors), [0]);
        assert_eq!(matches(&entries, "0cdef0", Scope::Colors).len(), 2);
        assert!(
            matches!(&entries[1].target,Target::Asset(Asset::ProjectColor(id)) if *id == ids[1])
        );
        assert!(matches(&entries, "ice", Scope::Artwork).is_empty());
    }

    #[test]
    fn finder_finds_named_and_unnamed_swatches_across_sets_and_skips_gaps() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let sets = colorsets::parse(
            "# sue paint color sets 2\nWinter\t- #0cdef0/Lagoon\nSummer\t#0cdef0 #84a515/Lagoon\n",
        );
        let mut entries = Vec::new();
        swatches(&mut entries, &sets);
        assert_eq!(entries.len(), 3);
        assert_eq!(matches(&entries, "winter lagoon", Scope::All), [0]);
        assert_eq!(matches(&entries, "lagoon", Scope::Colors), [0, 2]);
        assert_eq!(matches(&entries, "#0CDEF0", Scope::Colors), [1, 0]);
        assert_eq!(matches(&entries, "84A515 summer", Scope::All), [2]);
        assert!(matches(&entries, "winter", Scope::Artwork).is_empty());
        assert!(matches!(
            entries[0].target,
            Target::Asset(Asset::Color {
                set: 0,
                cell: 1,
                ..
            })
        ));
    }

    #[test]
    fn finder_distinguishes_a_local_material_by_tag_despite_a_duplicate_title() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let kinds = materials::MaterialKinds::builtin();
        let library = materials::Library::scan(&kinds, None);
        let mut items = library.entries();
        let mut local = items.pop().unwrap();
        let mut built_in = items.pop().unwrap();
        local.material.name = "Floración".into();
        built_in.material.name = local.material.name.clone();
        local.material.kind = materials::IMAGE.into();
        local.material.source = materials::Source::File("missing.png".into());
        local.tags = vec!["garden".into(), "primavera".into()];
        local.used = 17;
        local.favorite = true;
        let id = local.id;
        let mut entries = Vec::new();
        material_entries(&mut entries, &kinds, &[built_in, local]);
        assert_eq!(matches(&entries, "FLORACIÓN", Scope::Materials), [0, 1]);
        assert_eq!(
            matches(&entries, "floración garden primavera", Scope::All),
            [1]
        );
        assert_eq!(
            matches(&entries, "recent favorite local images", Scope::Materials),
            [1]
        );
        assert!(matches!(entries[1].target, Target::Asset(Asset::Material(found)) if found == id));
        assert!(matches(&entries, "garden", Scope::Stamps).is_empty());
    }

    #[test]
    fn finder_selects_the_layer_in_the_right_canvas_without_opening_a_closed_folder() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut arena = Arena::new();
        let mut history = sue_core::UndoStack::new();
        let mut add = |name: &str| {
            let (edit, canvas) = doc::create(&doc::NewPicture {
                name: name.into(),
                width: 8,
                height: 8,
                ..Default::default()
            })
            .unwrap();
            history.apply(&mut arena, edit).unwrap();
            canvas
        };
        let first = add("Sunrise");
        let second = add("Sunset");
        let layer = *picture::layers(&arena, second).last().unwrap();
        for canvas in [first, second] {
            let ink = *picture::layers(&arena, canvas).last().unwrap();
            history
                .apply(&mut arena, sue_core::txn::Rename::new(ink, "Cloud ink"))
                .unwrap();
        }
        let (insert, folder) = doc::new_folder(&arena, second, Some(layer), true);
        history.apply(&mut arena, insert).unwrap();
        history
            .apply(&mut arena, doc::set(folder, doc::OPEN, false))
            .unwrap();
        let mut entries = Vec::new();
        artwork(&mut entries, &arena);
        let found = matches(&entries, "sunset cloud ink", Scope::Artwork);
        assert_eq!(found.len(), 1);
        assert!(
            matches!(entries[found[0]].target, Target::Asset(Asset::Artwork { canvas, layer: Some(id) }) if canvas == second && id == layer)
        );
        let revision = arena.revision();
        let mut paint = SuePaint::default();
        paint.activate(&arena, first);
        assert!(!paint.open_found_artwork(&arena, first, Some(layer)));
        assert_eq!(paint.picture(), Some(first));
        assert!(paint.open_found_artwork(&arena, second, Some(layer)));
        assert_eq!(paint.picture(), Some(second));
        assert_eq!(paint.layer(), Some(layer));
        assert_eq!(paint.layer_palette.reveal, Some(layer));
        assert!(
            paint
                .layer_palette
                .search
                .as_ref()
                .unwrap()
                .matches(&arena, layer)
        );
        assert!(!doc::is_open(&arena, folder));
        assert_eq!(arena.revision(), revision);
        assert!(!paint.open_found_artwork(&Arena::new(), second, Some(layer)));
        assert_eq!(paint.picture(), Some(second));
    }

    #[test]
    fn finder_stamps_keep_white_paper_inside_an_opaque_color_tip() {
        let mut paint = SuePaint::default();
        let image = brush::TipShape::from_imported_rgba(
            "Finder red and white stamp",
            &[
                255, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 255, 255, 255, 255, 255,
            ],
            2,
            2,
        )
        .unwrap();
        assert!(image.colors.is_none() && image.opaque_rgba.is_some());
        let shape = brush::register_shape(image);
        assert!(paint.pick_found_stamp(shape, None));
        let sub = paint.toolbox.current();
        assert!(sub.tip.keep_colors);
        let line = crate::canvas::engine::brush_of(sub, false, false).unwrap();
        assert!(line.pictures[0].1.coverage.iter().all(|&a| a == 255));
        assert!(line.pictures[0].1.rgb.is_some());
        let transparent = crate::canvas::engine::brush_of(sub, true, false).unwrap();
        assert!(transparent.preset.erase);
        assert_eq!(&*transparent.pictures[0].1.coverage, &[179, 0, 179, 0]);
        assert!(transparent.pictures[0].1.rgb.is_none());
        let mut tinted = sub.clone();
        tinted.tip.keep_colors = false;
        let mono = crate::canvas::engine::brush_of(&tinted, false, false).unwrap();
        assert!(!mono.preset.erase);
        assert_eq!(mono.pictures, transparent.pictures);
        assert!(sub.tip.keep_colors);
    }

    #[test]
    fn finder_adds_a_stamp_once_without_replacing_the_picked_brush() {
        let mut paint = SuePaint::default();
        let before = paint.toolbox.current().clone();
        let shape = brush::register_shape(brush::TipShape {
            name: "Finder test stamp".into(),
            side: 1,
            long: 1,
            cover: vec![1.0],
            colors: Some(vec![[1.0, 0.5, 0.0]]),
            opaque_rgba: None,
        });
        assert!(!paint.pick_found_stamp(0, None));
        assert!(paint.pick_found_stamp(shape, None));
        assert_eq!(stamp_shape(paint.toolbox.current()), Some(shape));
        assert!(paint.toolbox.current().tip.keep_colors);
        assert!(
            paint
                .toolbox
                .slots()
                .iter()
                .flat_map(|slot| slot.subs())
                .any(|sub| sub == &before)
        );
        let mut entries = Vec::new();
        paint.stamp_entries(&mut entries, &[]);
        let index = matches(&entries, "Finder test stamp", Scope::Stamps)[0];
        let Target::Asset(Asset::Stamp { brush, .. }) = entries[index].target else {
            panic!()
        };
        assert!(brush.is_some());
        assert!(paint.pick_found_stamp(shape, brush));
        assert_eq!(
            paint
                .toolbox
                .slots()
                .iter()
                .flat_map(|slot| slot.subs())
                .filter(|sub| stamp_shape(sub) == Some(shape))
                .count(),
            1
        );
    }
}
