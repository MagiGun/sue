//! Materials, brush tips made from images, imported brushes, and color
//! sets saved to the settings.

use std::path::Path;

use sue_wm::AppletContext;

use super::{SuePaint, later};
use crate::doc;

/// What `selection` holds of `layer`, just as large as it needs to be, as
/// a brush tip: its coverage comes from the alpha. `None` where it is
/// empty.
fn tip_cut(
    layer: &sue_core::RasterTile2D,
    selection: &crate::select::Selection,
) -> Option<([u32; 2], Vec<u8>)> {
    let bytes = layer.bytes()?;
    let (w, h) = (layer.width(), layer.height());
    let mask = selection.mask();
    let (mut min, mut max) = ([u32::MAX; 2], [0_u32; 2]);
    let rows = bytes.chunks(w as usize * 4).zip(mask.chunks(w as usize));
    for (y, (row, cover)) in (0..h).zip(rows) {
        let inked = |(pixel, cover): (&[u8; 4], &u8)| pixel[3] > 0 && *cover > 0;
        let mut pixels = row.as_chunks::<4>().0.iter().zip(cover);
        let Some(first) = pixels.clone().position(inked) else {
            continue;
        };
        let last = pixels.rposition(inked).unwrap_or(first);
        min = [min[0].min(first as u32), min[1].min(y)];
        max = [max[0].max(last as u32 + 1), y + 1];
    }
    if max[0] <= min[0] || max[1] <= min[1] {
        return None;
    }
    let (cw, ch) = (max[0] - min[0], max[1] - min[1]);
    let mut cut = Vec::with_capacity(cw as usize * ch as usize * 4);
    for y in min[1]..max[1] {
        for x in min[0]..max[0] {
            let index = y as usize * w as usize + x as usize;
            let [r, g, b, alpha] = bytes.as_chunks::<4>().0[index];
            // Dark paint on clear: never opaque all over.
            let alpha = u32::from(alpha) * u32::from(mask[index]) / 255;
            cut.extend([r, g, b, alpha.min(254) as u8]);
        }
    }
    Some(([cw, ch], cut))
}

impl SuePaint {
    /// Puts `tile` (RGBA8) on a new layer named `name` above the current
    /// one, fitted inside the canvas with its middle at the picture point
    /// `at` (in the middle without one): a picture dropped on the canvas
    /// from the Item Bank or the Material palette. One undo step.
    /// Returns `true` when it was added.
    pub(crate) fn paste_picture_at(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        tile: &sue_core::RasterTile2D,
        at: Option<[f32; 2]>,
    ) -> bool {
        if self.endless_refuses(cx) {
            return false;
        }
        let Some(picture) = self.picture() else {
            return false;
        };
        let Some(size) = cx
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size)
        else {
            return false;
        };
        let Some(raster) = crate::materials::placed(tile, size, at) else {
            cx.fail(tr!("cannot-read-the-material", name = name));
            return false;
        };
        match doc::add_layer_pixels(
            &cx.world.arena,
            picture,
            self.layer(),
            name.to_owned(),
            raster,
        ) {
            Ok((spawn, id)) => {
                let added =
                    Self::apply(cx, doc::Edit::new(tr!("paste-2", name = name)).then(spawn));
                if added && let Some(doc) = self.doc_mut() {
                    doc.layer = Some(id);
                }
                added
            }
            Err(error) => {
                cx.fail(error);
                false
            }
        }
    }

    /// Edit, Register Material, Image (full guide 00:45:18, FG-11,
    /// FGV-48): keeps the current layer as a picture material where the
    /// form says, with its tags and how it is pasted; as a brush tip
    /// shape too (so a tip picker finds it, by its tags as well) and as a
    /// paper brushes can lay, when the form asks.
    pub(crate) fn register_material(
        &mut self,
        cx: &mut AppletContext<'_>,
        form: &crate::dialogs::RegisterForm,
    ) {
        use crate::material_props::Keep;
        let (Some(folder), Some(layer)) = (crate::materials::location(cx), self.layer()) else {
            return;
        };
        let Some(raster) = doc::raster(&cx.world.arena, layer) else {
            return;
        };
        let name = form.name.trim();
        let png = match crate::materials::cut_png(raster) {
            Ok(png) => png,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let file_name = format!("{}.png", file_safe(name));
        let write = |keep: Keep| -> Result<std::path::PathBuf, String> {
            let dir = folder.join(keep.dir());
            sue_platform::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
            let path = dir.join(&file_name);
            sue_platform::write_atomic(&path, &png).map_err(|error| error.to_string())?;
            Ok(path)
        };
        let path = match write(form.keep) {
            Ok(path) => path,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        if form.props != crate::material_props::MaterialProps::default()
            && let Err(error) = form.props.write(&path)
        {
            cx.fail(error);
        }
        let stem = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        // As a brush tip: kept with the tips, so it comes back next time,
        // and a shape every tip picker lists now.
        let decoded = sue_io::decode_png(&png).ok();
        let pixels = decoded.as_ref().and_then(|decoded| {
            Some((
                decoded.tile.bytes()?,
                decoded.tile.width(),
                decoded.tile.height(),
            ))
        });
        if form.brush_tip {
            if form.keep != Keep::BrushTips
                && let Err(error) = write(Keep::BrushTips)
            {
                cx.fail(error);
            }
            if let Some((bytes, w, h)) = pixels
                && let Some(shape) = crate::brush::TipShape::from_rgba(&stem, bytes, w, h)
            {
                crate::brush::register_shape(shape);
            }
        }
        if form.props.paper
            && let Some((bytes, w, h)) = pixels
        {
            crate::material_props::register_paper(&stem, bytes, w, h);
        }
        self.hub.materials_changed();
        // Its tags, on every place it was kept.
        let tags = crate::materials::tags_of(&form.tags);
        if !tags.is_empty() {
            let kinds = self.material_kinds.clone();
            let library = self.hub.library(&kinds, Some(folder.clone()));
            let found: Vec<sue_core::EntityId> = library
                .entries()
                .into_iter()
                .filter(|entry| {
                    entry.material.name == stem
                        && matches!(
                            entry.material.kind.as_str(),
                            crate::materials::IMAGE | crate::materials::TIP
                        )
                })
                .map(|entry| entry.id)
                .collect();
            for id in found {
                if let Err(error) = library.set_tags(&[(id, tags.clone())]) {
                    cx.fail(error);
                }
            }
        }
        cx.notify(tr!("is-in-the-material-palette", name = name));
        self.panels.color_set = true;
        self.set_tab = 2;
        let kind = if form.keep == Keep::BrushTips {
            crate::materials::TIP
        } else {
            crate::materials::IMAGE
        };
        self.material_kind = self
            .material_kinds
            .iter()
            .position(|found| found.id == kind)
            .map_or(0, |index| index as u8 + 1);
        self.material_pick = Some(stem);
    }

    /// Writes the color sets to Sue Paint's data folder.
    pub(crate) fn save_color_sets(&self, cx: &mut AppletContext<'_>) {
        if let Err(error) = self
            .color_sets
            .save(crate::colorsets::folder(cx).as_deref())
        {
            cx.fail(tr!(
                "cannot-save-the-color-sets",
                error = crate::why(&error)
            ));
        }
    }

    /// Edit, Create Brush Tip from Image: the current layer (inside the
    /// selection) becomes a brush tip shape, kept in Sue Paint's data
    /// folder, and a new Brush sub tool paints with it.
    pub(crate) fn make_brush_tip(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let (Some(layer), Some(selection)) = (self.layer(), self.selection_or_all(arena)) else {
            return;
        };
        let Some(raster) = doc::raster(arena, layer) else {
            return;
        };
        let long = later::takes_long(later::pixels([raster.width(), raster.height()]));
        self.later(cx, &tr!("brush-tip"), long, move |arena, _| {
            let cut = doc::raster(arena, layer).and_then(|raster| tip_cut(raster, &selection));
            Ok(Box::new(move |paint, cx| match cut {
                Some((size, cut)) => paint.keep_brush_tip(cx, size, &cut),
                None => cx.fail(tr!("draw-tips-shape-layer-first")),
            }))
        });
    }

    /// The tip [`Self::make_brush_tip`] cut out: kept with the materials
    /// and a new sub tool of the Brush.
    fn keep_brush_tip(&mut self, cx: &mut AppletContext<'_>, [cw, ch]: [u32; 2], cut: &[u8]) {
        let name = tr!("tip", value = crate::brush::shapes().len() + 1);
        let Some(shape) = crate::brush::TipShape::from_rgba(&name, cut, cw, ch) else {
            return;
        };
        if let Some(folder) = crate::materials::location(cx).map(|folder| folder.join("tips"))
            && let Ok(png) = sue_io::encode_png_rgba(cw, ch, cut)
        {
            let _ = sue_platform::fs::create_dir_all(&folder)
                .and_then(|()| sue_platform::fs::write(folder.join(format!("{name}.png")), png));
        }
        let id = crate::brush::register_shape(shape);
        let tip = crate::brush::Tip {
            size: (cw.max(ch) as f32).clamp(8.0, 200.0),
            shape: id,
            spacing: 0.25,
            ..crate::brush::Tip::default()
        };
        self.toolbox.add_sub(crate::tools::SubTool::new(
            crate::tools::Tool::Brush,
            &name,
            0,
            tip,
        ));
    }

    /// Add from downloads: the brushes in a file people downloaded (Clip
    /// Studio Paint's `.sut`, Photoshop's `.abr`, GIMP's `.gbr` and `.gih`,
    /// or a picture) become sub tools of the tool out (the Brush tool when
    /// it does not paint). Their tips are kept with the other brush tips in
    /// the materials location, so they come back next time.
    pub(crate) fn import_brushes(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if super::has_extension(path, &["suebrush"]) {
            return self.review_brush_set(cx, path);
        }
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let brushes = match sue_platform::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| sue_io::brushes::read(&file, &bytes))
        {
            Ok(brushes) => brushes,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        self.add_imported_brushes(cx, &file, brushes);
    }

    pub(super) fn add_imported_brushes(
        &mut self,
        cx: &mut AppletContext<'_>,
        file: &str,
        brushes: Vec<sue_io::brushes::ImportedBrush>,
    ) {
        let tool = self.toolbox.tool();
        let tool = if tool.paints() && tool != crate::tools::Tool::Eraser {
            tool
        } else {
            crate::tools::Tool::Brush
        };
        let folder = crate::materials::location(cx);
        let mut added = 0;
        let mut status = sue_io::brushes::sut::MaterialStatus::default();
        let mut issues = super::files::review::Brushes::default();
        let mut saved = true;
        for brush in brushes {
            let Some((sub, kept)) = downloaded_sub_tool(tool, &brush, folder.as_deref()) else {
                issues.skipped(&brush.name);
                continue;
            };
            issues.added(&brush.name, brush.status, kept);
            status.thumbnail |= brush.status.thumbnail;
            status.missing |= brush.status.missing;
            saved &= kept;
            self.toolbox.add_sub(sub);
            added += 1;
        }
        if added == 0 {
            cx.fail(tr!("no-brush-in-file", file = file));
        } else {
            let picked = self.toolbox.current();
            self.files.review.brushes(
                file,
                issues,
                added,
                picked.tool.id(),
                &crate::localize(&picked.name),
            );
            let mut notes = vec![tr!("brushes-added-from", count = added, file = file)];
            if status.thumbnail {
                notes.push(tr!("brush-import-thumbnail"));
            }
            if status.missing {
                notes.push(tr!("brush-import-missing"));
            }
            if !saved {
                notes.push(tr!("brush-import-temporary"));
            }
            cx.notify(notes.join(". "));
        }
    }
}

/// The downloaded sub tool, and whether its pictures will be available
/// next time. Keep the preset's input, paint behaviours and tool rows
/// even for a picture tip.
fn downloaded_sub_tool(
    tool: crate::tools::Tool,
    brush: &sue_io::brushes::ImportedBrush,
    folder: Option<&Path>,
) -> Option<(crate::tools::SubTool, bool)> {
    use sue_brush::paint::PaperChoice;
    let tips = folder.map(|root| root.join("tips"));
    let imported = crate::decoration::imported_shapes(brush, tips.as_deref());
    let Some(preset) = &brush.preset else {
        let imported = imported?;
        return Some((
            crate::tools::SubTool::new(tool, &brush.name, 0, imported.tip),
            imported.saved,
        ));
    };
    let mut sub = crate::brush_rows::from_preset(tool, preset);
    sub.name.clone_from(&brush.name);
    let mut saved = true;
    if let Some(imported) = imported {
        sub.tip = imported.tip;
        saved = imported.saved;
        if let Some(rows) = &mut sub.brush_rows.preset {
            rows.tips = if imported.shapes.len() > 1 {
                imported.shapes
            } else {
                Vec::new()
            };
        }
    } else if !brush.tips.is_empty() {
        return None;
    }
    if let Some(behaviours) = &mut sub.behaviours {
        // The file identifies a picture by its PNG. The brush engine
        // identifies it by dimensions and coverage, including on replay.
        for resource in &brush.resources {
            let hash = resource.hash();
            let paper = behaviours
                .texture
                .as_ref()
                .is_some_and(|texture| texture.paper == PaperChoice::Picture(hash));
            let id: String = hash[..8].iter().map(|byte| format!("{byte:02x}")).collect();
            let short: String = file_safe(&brush.name).chars().take(64).collect();
            let name = format!("{short} {id}");
            let mut register = |as_paper| {
                let mapped =
                    crate::material_props::register_brush_picture(&name, &resource.png, as_paper)?;
                saved &= folder.is_some_and(|root| {
                    let dir = crate::material_props::brush_pictures(root, as_paper);
                    sue_platform::fs::create_dir_all(&dir)
                        .and_then(|()| {
                            sue_platform::write_atomic(
                                &dir.join(format!("{name}.png")),
                                &resource.png,
                            )
                        })
                        .is_ok()
                });
                Some(mapped)
            };
            if let Some(texture) = &mut behaviours.texture
                && paper
            {
                texture.paper = PaperChoice::Picture(register(true)?);
            }
            if let Some(dual) = &mut behaviours.dual
                && dual.pictures.contains(&hash)
            {
                // A paper tiles edge to edge. The same picture used as
                // a second stamp is centered in a square instead.
                let mapped = register(false)?;
                for picture in &mut dual.pictures {
                    if *picture == hash {
                        *picture = mapped;
                    }
                }
            }
        }
    }
    Some((sub, saved))
}

/// `name` as a file name: the characters no file system takes become
/// underscores, and an empty name is `material`.
fn file_safe(name: &str) -> String {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if safe.trim_matches(['.', ' ']).is_empty() {
        "material".to_owned()
    } else {
        safe
    }
}

#[cfg(test)]
mod pencil;

#[cfg(test)]
mod sut_contacts;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imported_sut_settings_and_resource_pixels_reach_the_live_brush_and_replay() {
        use sue_brush::paint::{Behaviours, DualBrush, PaperChoice, TextureChoice};
        use sue_io::brushes::sut::{self, TipPicture};
        use sue_model::brush::{EngineKind, Pick, PictureRef, TipSource};

        let picture = |side: u32, alpha: u8| {
            let rgba: Vec<u8> = (0..side * side)
                .flat_map(|at| [0, 0, 0, if at % 2 == 0 { alpha } else { 255 }])
                .collect();
            TipPicture {
                png: sue_io::encode_png_rgba(side, side, &rgba).unwrap(),
            }
        };
        let pictures = [picture(300, 17), picture(30, 85), picture(220, 40)];
        let mut preset = sue_brush::presets::find("sue.pen.g_pen").unwrap();
        preset.name = "Imported three materials".to_owned();
        preset.engine = EngineKind::Dab;
        preset.tip = TipSource::Images {
            pictures: vec![PictureRef::Hash(pictures[0].hash())],
            pick: Pick::Sequence,
            keep_colors: false,
        };
        preset.input.stabilization = 29;
        let mut behaviours = Behaviours::from_preset(&preset);
        behaviours.dual = Some(DualBrush {
            pictures: vec![pictures[1].hash()],
            ..DualBrush::default()
        });
        behaviours.texture = Some(TextureChoice {
            paper: PaperChoice::Picture(pictures[2].hash()),
            settings: sue_brush::texture::TextureSettings {
                strength: 0.7,
                ..Default::default()
            },
        });
        behaviours.write_to(&mut preset);
        let file = sut::export(&preset, &|hash| {
            pictures
                .iter()
                .find(|pic| pic.hash() == *hash)
                .map(|pic| pic.png.clone())
        })
        .unwrap();
        let brush = sue_io::brushes::read("materials.sut", &file)
            .unwrap()
            .remove(0);
        let tool = crate::tools::Tool::Brush;
        let root = std::env::temp_dir().join(format!("sue-imported-{}", sue_core::EntityId::new()));
        std::fs::create_dir(&root).unwrap();
        let (sub, saved) = downloaded_sub_tool(tool, &brush, Some(&root)).unwrap();
        assert!(saved);
        assert_eq!(sub.stabilization, 29);
        assert!(sub.tip.size_by.pressure);
        assert_eq!(
            sub.tip.size_by,
            crate::brush::Tip::from_text(&sue_brush::presets::legacy_text(&preset)).size_by
        );
        assert_eq!(crate::material_props::load_papers(&root), 1);
        let kept = crate::brush_rows::to_preset(&sub).unwrap();
        let restored = crate::brush_rows::from_preset(tool, &kept);
        for current in [sub, restored] {
            let line = crate::canvas::engine::brush_of(&current, false, false).unwrap();
            assert_eq!(line.preset.input.stabilization, 29);
            let resources = line.resources();
            assert_eq!(resources.pictures.len(), 1);
            assert_eq!(resources.dual_pictures.len(), 1);
            assert!(resources.paper.is_some());
            assert_eq!(line.pictures.len(), 3);
            for (side, alpha) in [(300, 17), (30, 85), (220, 40)] {
                let (_, pic) = line
                    .pictures
                    .iter()
                    .find(|(_, pic)| pic.width == side)
                    .unwrap();
                assert_eq!(pic.coverage[..4], [alpha, 255, alpha, 255]);
            }
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_downloaded_brush_without_a_picture_paints_with_its_settings() {
        let pen = sue_brush::presets::find("sue.pen.g_pen").expect("a built-in pen");
        let brush = sue_io::brushes::ImportedBrush {
            name: "Round".to_owned(),
            preset: Some(pen),
            ..sue_io::brushes::ImportedBrush::default()
        };
        let tool = crate::tools::Tool::Brush;
        let (sub, _) =
            downloaded_sub_tool(tool, &brush, None).expect("no picture is no reason to refuse");
        let tip = sub.tip;
        assert_eq!((tip.size, tip.taper_start, tip.shape), (10.0, 20.0, 0));
        // A file that says nothing of its brushes still has nothing to add.
        let bare = sue_io::brushes::ImportedBrush::default();
        assert!(downloaded_sub_tool(tool, &bare, None).is_none());
    }
}
