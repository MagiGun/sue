//! A picture of Sue's into a [`ClipDocument`]: every folder and layer as
//! it stacks, in its folder, with its style, pixels and mask. A layer
//! imported from a `.clip` and not changed since (its fingerprint is the
//! one its `clip.foreign` component was made with) goes back exactly as
//! it was read, with everything Sue does not map; a changed one is
//! written from Sue's model, retaining independent masks and effects.
//! What lies beyond the layers comes back while the canvas keeps its size.

use sue_core::{Arena, ComponentKind, Entity, EntityId, PixelFormat, RasterTile2D};
use sue_io::clip::native::{boxes, text_columns};
use sue_io::clip::{
    ClipAlign, ClipBitmap, ClipContent, ClipDocument, ClipLayer, ClipLayerPath, ClipMask, Columns,
    RASTER,
};
use sue_model::picture::{self, LayerKind};
use sue_model::{BlendMode, Foreign, class};

use super::report::{Line, Outcome, Report};
use super::{FORMAT, composite_of, extras, keep, layers, print};
use crate::doc;

#[cfg(test)]
mod rows;

/// The kept data of `part` on `entity`, when it is the `.clip`
/// converter's.
fn kept<'a>(entity: &'a Entity, part: &str) -> Option<&'a Foreign> {
    entity.ext::<Foreign>().filter(|foreign| {
        foreign.format == FORMAT
            && (foreign.part == part || (part == "layer" && foreign.part == "layer-copy"))
    })
}

/// `value` 0 to 1 as 0 to 255.
fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A raster's pixels as straight RGBA8.
fn rgba(raster: &RasterTile2D) -> Option<Vec<u8>> {
    match raster.format() {
        PixelFormat::Rgba8 => raster.bytes().map(<[u8]>::to_vec),
        PixelFormat::Gray8 => raster
            .bytes()
            .map(|bytes| bytes.iter().flat_map(|v| [*v, *v, *v, 255]).collect()),
        PixelFormat::RgbaF32 => raster
            .f32_samples()
            .map(|samples| samples.iter().map(|s| unit_byte(*s)).collect()),
    }
}

/// How a layer of `content` comes out: in Clip Studio's own storage when
/// it has a place for it (and whether something of it is lost there,
/// kept in Sue's own tables), else live for Sue only.
fn native_outcome(content: &ClipContent) -> (Outcome, bool) {
    match sue_io::clip::native::clip_studio_fit(content) {
        Some(lost) => (Outcome::Native, lost),
        None => (Outcome::Live, false),
    }
}

/// How a layer changed in Sue comes out, by what its kept data was: one
/// Clip Studio drew from more than pixels (text, vector lines, a
/// correction, a fill) is written as its pixels only, and its own data
/// is gone from the file.
fn lost(layer: &ClipLayer) -> Outcome {
    if super::to_sue::drawn_by_clip_studio(&layer.columns)
        || !(layer.layer_type == RASTER || layer.is_paper() || layer.is_folder())
    {
        Outcome::Flattened
    } else {
        Outcome::Exact
    }
}

/// A rename, a lock or other row-only edit must not strip native
/// adjustments, extra text boxes, embedded effects or unknown columns.
/// Compare the whole layer and mask with only these fields restored.
/// Return the composite number to write if the row can be reused.
fn row_composite(
    entity: &Entity,
    mask: Option<&Entity>,
    foreign: &Foreign,
    original: &ClipLayer,
) -> Option<i64> {
    let mut properties = entity.properties().clone();
    super::to_sue::apply_style(&mut properties, original);
    if (entity.name() == original.name && properties == *entity.properties())
        || !foreign.unchanged(&print::layer_as(entity, mask, &original.name, &properties))
    {
        return None;
    }
    // Closing a folder must preserve a native mode that Sue could only
    // approximate when the file was opened.
    let blend = entity.property(picture::BLEND);
    if blend == properties.get(picture::BLEND) {
        return Some(original.composite);
    }
    let mode = match blend {
        Some(value) => BlendMode::from_name(value.as_str()?)?,
        None if original.is_folder() => BlendMode::Through,
        None => BlendMode::Normal,
    };
    (original.is_folder() || mode != BlendMode::Through).then(|| composite_of(mode))
}

/// Import pads a mask to cover at least its layer. Compare the actual
/// coverage, including that padding, before reusing the original tiles.
/// An edit outside the stored rectangle must also invalidate the copy.
fn unchanged_mask(original: &ClipLayer, raster: &RasterTile2D, at: [i64; 2]) -> bool {
    let (Some(mask), Some([x, y]), Some(gray)) =
        (&original.mask, original.mask_at(), raster.bytes())
    else {
        return false;
    };
    if raster.format() != PixelFormat::Gray8 || raster.width() == 0 {
        return false;
    }
    let (Ok(dx), Ok(dy)) = (
        usize::try_from(x.saturating_sub(at[0])),
        usize::try_from(y.saturating_sub(at[1])),
    ) else {
        return false;
    };
    let Ok(pixels) = mask.bitmap.decode() else {
        return false;
    };
    let (w, h) = (pixels.width as usize, pixels.height as usize);
    let stride = raster.width() as usize;
    if pixels.channels != 1
        || dx.saturating_add(w) > stride
        || dy.saturating_add(h) > raster.height() as usize
    {
        return false;
    }
    let outside = if mask.bitmap.white() { 255 } else { 0 };
    let blank = |row: &[u8]| row.iter().all(|&byte| byte == outside);
    gray.chunks_exact(stride).enumerate().all(|(row, bytes)| {
        if row < dy || row >= dy + h {
            return blank(bytes);
        }
        let start = (row - dy) * w;
        blank(&bytes[..dx])
            && bytes[dx..dx + w] == pixels.data[start..start + w]
            && blank(&bytes[dx + w..])
    })
}

/// Gives a text layer the columns Clip Studio reads, from what its row
/// held before. `room` is the size of the words as Sue drew them.
fn put_text(layer: &mut ClipLayer, original: &Columns, room: Option<[f32; 2]>, dpi: f64) {
    let Some(ClipContent::Text(text)) = &layer.content else {
        return;
    };
    if text.runs.iter().all(|run| run.text.is_empty()) {
        return;
    }
    let columns = text_columns(text, room, dpi, original, layer.offset);
    layer.layer_type = sue_io::clip::native::DRAWN;
    layer.columns.extend(
        columns
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value)),
    );
}

/// Transfer independent native fields. Preserve the primary text
/// records across unrelated changes, but never reuse stale render ids.
fn preserve_details(
    layer: &mut ClipLayer,
    original: ClipLayer,
    room: Option<[f32; 2]>,
    dpi: f64,
) -> bool {
    // The row of a layer with several texts stays on their folder, whose
    // own effects would be the layer's.
    if boxes::held(&original) && layer.is_folder() {
        if layer.effects.is_none() && !layer.draw_color.enabled() {
            layer.id = original.id;
            layer.uuid = original.uuid;
            layer.effects = original.effects;
            layer.draw_color = original.draw_color;
            layer.columns = original.columns;
        }
        return false;
    }
    // A brush mark needs fresh tiles, but the timeline targets the row.
    if original.layer_type == RASTER && layer.layer_type == RASTER {
        layer.id = original.id;
        layer.uuid.clone_from(&original.uuid);
    }
    let mut same_text = false;
    let mut text = false;
    let mut approximate = false;
    if let (Some(ClipContent::Text(before)), Some(ClipContent::Text(after))) =
        (&original.content, &mut layer.content)
    {
        text = true;
        layer.id = original.id;
        layer.uuid = original.uuid;
        layer.visibility |= original.visibility & !3;
        // Paint has no frame or full-justification control. They can
        // still travel with the words in the editable text part.
        after.frame = before.frame;
        if after.align == ClipAlign::Start && before.align == ClipAlign::Justify {
            after.align = before.align;
        }
        approximate = after.frame.is_some() || after.align == ClipAlign::Justify;
        same_text = before == after && layer.offset == original.offset;
        if same_text {
            layer.layer_type = original.layer_type;
        } else {
            // Rebuild the primary records now so the document contains
            // only the visible language even before its bytes are written.
            put_text(layer, &original.columns, room, dpi);
        }
    }
    let same_effects = layer.effects == original.effects;
    let has_mask = layer.mask.is_some();
    layer
        .columns
        .extend(original.columns.into_iter().filter(|(key, _)| {
            (same_effects && key.starts_with("LayerEffect"))
                || (has_mask && key == "LayerMasking")
                || (text && key.starts_with("TextLayer") && (same_text || key.contains("Array")))
                || (same_text
                    && matches!(
                        key.as_str(),
                        "DrawToRenderOffscreenType"
                            | "DrawToRenderMipmapType"
                            | "MoveOffsetAndExpandType"
                            | "MaterialContentType"
                    ))
        }));
    approximate
}

/// `ink` over `under`, both straight RGBA.
fn over(under: &mut [u8], ink: &[u8]) {
    let (a, b) = (u32::from(ink[3]), u32::from(under[3]));
    if a == 0 {
        return;
    }
    if a == 255 || b == 0 {
        under.copy_from_slice(ink);
        return;
    }
    let rest = b * (255 - a);
    let all = a * 255 + rest;
    for i in 0..3 {
        let mixed = u32::from(ink[i]) * a * 255 + u32::from(under[i]) * rest;
        under[i] = ((mixed + all / 2) / all) as u8;
    }
    under[3] = ((all + 127) / 255) as u8;
}

struct Writing<'a> {
    arena: &'a Arena,
    picture: EntityId,
    /// The layers that stand for a World Space camera.
    stills: &'a [EntityId],
    size: [u32; 2],
    dpi: f64,
    report: Report,
    /// Where each layer written went in the file's tree.
    paths: Vec<(EntityId, ClipLayerPath)>,
    /// Every layer went back exactly as it was read.
    all_kept: bool,
    /// Where the layers written again from Sue's model went.
    remade: Vec<ClipLayerPath>,
}

/// A layer that is nothing but words, which a text layer of Clip Studio
/// can hold beside others.
fn only_words(arena: &Arena, id: EntityId) -> bool {
    arena.get_by_id(id).is_ok_and(|entity| {
        entity.class() == doc::TEXT && entity.ext::<sue_model::Animation>().is_none()
    })
}

impl Writing<'_> {
    /// `folder`, whose row was that of a text layer with several boxes,
    /// as that layer again, or as an ordinary folder when something in
    /// it is more than words. `since` is how many layers were written
    /// before the ones in it.
    fn gathered(&mut self, folder: ClipLayer, since: [usize; 2]) -> ClipLayer {
        if !boxes::held(&folder) {
            return folder;
        }
        let inside: Vec<EntityId> = self.paths[since[0]..].iter().map(|(id, _)| *id).collect();
        let words = inside
            .iter()
            .all(|id| only_words(self.arena, *id) && !extras::timed(self.arena, self.picture, *id));
        let joined = if words {
            boxes::join(folder, self.dpi)
        } else {
            Err(Box::new(boxes::apart(folder)))
        };
        match joined {
            Ok((mut layer, same)) => {
                self.paths.truncate(since[0]);
                self.remade.truncate(since[1]);
                if !same && let Some(pixels) = self.words_drawn(&inside) {
                    let [width, height] = self.size;
                    layer.pixels = Some(ClipBitmap::color(width, height, &pixels));
                    layer.render_offset = layer.offset.map(|at| -at);
                }
                self.all_kept &= same;
                layer
            }
            Err(folder) => {
                self.all_kept = false;
                *folder
            }
        }
    }

    /// The words of `layers`, bottom first, over the whole canvas.
    fn words_drawn(&self, layers: &[EntityId]) -> Option<Vec<u8>> {
        let [width, height] = self.size.map(i64::from);
        let mut out = vec![0_u8; usize::try_from(width * height * 4).ok()?];
        for id in layers {
            let entity = self.arena.get_by_id(*id).ok()?;
            let raster = doc::raster(self.arena, *id)?;
            let [x, y] = picture::LayerStyle::of(entity).offset;
            let (bytes, w) = (raster.bytes()?, i64::from(raster.width()));
            for row in y.max(0)..(y + i64::from(raster.height())).min(height) {
                for column in x.max(0)..(x + w).min(width) {
                    let from = (((row - y) * w + column - x) * 4) as usize;
                    let to = ((row * width + column) * 4) as usize;
                    over(&mut out[to..to + 4], &bytes[from..from + 4]);
                }
            }
        }
        Some(out)
    }

    /// The layers whose folder is `parent` (at `at` in the file's tree),
    /// bottom first.
    fn layers(
        &mut self,
        stack: &[doc::LayerInfo],
        parent: Option<EntityId>,
        at: &mut Vec<u32>,
    ) -> Vec<ClipLayer> {
        let mut out = Vec::new();
        for info in stack
            .iter()
            .filter(|info| doc::folder_of(self.arena, info.id) == parent)
        {
            let Ok(entity) = self.arena.get_by_id(info.id) else {
                continue;
            };
            at.push(u32::try_from(out.len()).unwrap_or(u32::MAX));
            let since = [self.paths.len(), self.remade.len()];
            let folder = doc::is_folder(self.arena, info.id);
            let children = if folder {
                self.layers(stack, Some(info.id), at)
            } else {
                Vec::new()
            };
            let path = ClipLayerPath(at.clone());
            at.pop();
            let mask =
                doc::mask_of(self.arena, info.id).and_then(|mask| self.arena.get_by_id(mask).ok());
            let mut previous = Outcome::Exact;
            let mut other_locks = 0;
            let mut original = None;
            if let Some(foreign) = kept(entity, "layer")
                && let Ok(mut layer) = keep::layer_from(&foreign.data)
            {
                if foreign.part == "layer-copy" {
                    // Even if a copy is now below the original, the
                    // writer must not allot it the original native IDs.
                    layer.id = 0;
                    layer.uuid.clear();
                    for bitmap in layer
                        .pixels
                        .iter_mut()
                        .chain(layer.mask.iter_mut().map(|mask| &mut mask.bitmap))
                    {
                        bitmap.ids = [0; 3];
                        bitmap.external.clear();
                    }
                    self.all_kept = false;
                }
                let unchanged = foreign.unchanged(&print::layer(entity, mask));
                let composite = if unchanged {
                    Some(layer.composite)
                } else {
                    row_composite(entity, mask, foreign, &layer)
                };
                if let Some(composite) = composite {
                    if !unchanged {
                        layer.name.clone_from(&info.name);
                        layer.composite = composite;
                        self.style(info, &mut layer);
                        self.all_kept = false;
                    }
                    layer.children = children;
                    layer = self.gathered(layer, since);
                    self.report
                        .lines
                        .push(Line::new(info.name.clone(), Outcome::Exact));
                    self.paths.push((info.id, path));
                    out.push(layer);
                    continue;
                }
                previous = lost(&layer);
                other_locks = layer.lock & !(super::LOCK_EDIT | super::LOCK_ALPHA);
                original = Some(layer);
            }
            self.all_kept = false;
            let made = if folder {
                Some((self.folder(info, children), Outcome::Exact, false))
            } else {
                self.layer(entity, info)
            }
            .map(|(layer, outcome, lost)| {
                // A rewritten native layer stays live. Sue-only corrections
                // have no rendered pixels to call a flattened copy.
                let outcome = if matches!(outcome, Outcome::Native | Outcome::SueOnly) {
                    outcome
                } else {
                    outcome.max(previous)
                };
                (layer, outcome, lost)
            });
            let Some((mut layer, mut outcome, mut approximated)) = made else {
                self.report
                    .lines
                    .push(Line::new(info.name.clone(), Outcome::LeftOut));
                continue;
            };
            let (effects, lost) = layers::effects_out(entity);
            layer.lock |= other_locks;
            approximated |= lost;
            if effects.is_some() && outcome == Outcome::Exact {
                outcome = Outcome::Live;
            }
            layer.effects = effects;
            if !layer.is_paper()
                && let Some(color) = layers::draw_color_out(entity)
            {
                layer.draw_color = color;
            }
            layer.palette_color = layers::palette_out(entity);
            if let Some(mask) = self.mask(info, &layer, original.as_mut()) {
                layer.mask = Some(mask);
                layer.set_mask_enabled(doc::mask_on(self.arena, info.id));
            }
            let room = crate::lettering::area_of(entity).map(|[x0, y0, x1, y1]| [x1 - x0, y1 - y0]);
            if let Some(original) = original {
                approximated |= preserve_details(&mut layer, original, room, self.dpi);
                layer = self.gathered(layer, since);
            } else {
                put_text(&mut layer, &Columns::new(), room, self.dpi);
            }
            let outcome = if self.stills.contains(&info.id) {
                Outcome::Flattened
            } else {
                outcome
            };
            self.report
                .lines
                .push(Line::new(info.name.clone(), outcome).lost(approximated));
            self.remade.push(path.clone());
            self.paths.push((info.id, path));
            out.push(layer);
        }
        out
    }

    fn style(&self, info: &doc::LayerInfo, layer: &mut ClipLayer) {
        if layer.is_folder() {
            layer.set_open(doc::is_open(self.arena, info.id));
            // An imported folder may have had only its closed bit set.
            if !layer.is_folder() {
                layer.folder = 1;
            }
        }
        layer.opacity = (f64::from(info.style.opacity.clamp(0.0, 1.0)) * 256.0).round() as i64;
        layer.set_visible(info.style.visible);
        layer.lock = (layer.lock & !(super::LOCK_EDIT | super::LOCK_ALPHA))
            | (i64::from(info.locked) * super::LOCK_EDIT)
            | (i64::from(info.alpha_locked) * super::LOCK_ALPHA);
        if layer.clipped() != info.style.clip {
            layer.clip = i64::from(info.style.clip);
        }
        layer.draft = info.style.draft;
        layer.reference = doc::is_reference(self.arena, info.id);
    }

    fn folder(&self, info: &doc::LayerInfo, children: Vec<ClipLayer>) -> ClipLayer {
        let mut layer = ClipLayer::folder(&info.name);
        layer.composite = composite_of(doc::folder_blend(self.arena, info.id));
        self.style(info, &mut layer);
        layer.children = children;
        layer
    }

    /// A layer that is not a folder, how it came out and whether
    /// something of it was lost; `None` for one Clip Studio has nothing
    /// for.
    fn layer(&self, entity: &Entity, info: &doc::LayerInfo) -> Option<(ClipLayer, Outcome, bool)> {
        let [width, height] = self.size;
        let (mut layer, outcome, lost) = match LayerKind::of(entity) {
            LayerKind::Paper => {
                let rgb = picture::paper_color(entity)
                    .to_space(sue_core::ColorSpace::Srgb)
                    .rgb;
                let color = rgb.map(unit_byte);
                (
                    ClipLayer::paper(&info.name, color, width, height),
                    Outcome::Exact,
                    false,
                )
            }
            LayerKind::Raster => {
                let raster = entity.component(ComponentKind::RasterTile2D)?.as_raster()?;
                let pixels = rgba(raster)?;
                let [x, y] = info.style.offset;
                let mut layer = ClipLayer::raster(
                    &info.name,
                    x,
                    y,
                    ClipBitmap::color(raster.width(), raster.height(), &pixels),
                );
                let format_lost = raster.format() != PixelFormat::Rgba8;
                if let Some((content, lost)) =
                    layers::content_out(self.arena, entity, [x, y], self.dpi)
                {
                    // Text and vector lines: Clip Studio gets them in its
                    // own storage where it has a place for them (and the
                    // pixels Sue drew), Sue gets the words and the lines.
                    let (outcome, studio_lost) = native_outcome(&content);
                    layer.content = Some(content);
                    (layer, outcome, lost || format_lost || studio_lost)
                } else {
                    // Frames, balloons, figures and the like ride on a
                    // raster: Clip Studio gets what they drew.
                    let more = entity.class() != class::LAYER
                        || entity.exts().any(|component| {
                            // Kept data and keyframes (the timeline's)
                            // go their own way.
                            let name = component.type_name();
                            name != <Foreign as sue_core::ComponentType>::NAME
                                && name != <sue_model::Animation as sue_core::ComponentType>::NAME
                        });
                    let outcome = if more {
                        Outcome::Flattened
                    } else {
                        Outcome::Exact
                    };
                    (layer, outcome, format_lost)
                }
            }
            LayerKind::Other => {
                let shown = crate::psd_io::shown_alone(self.arena, self.picture, info.id);
                let (pixels, [x, y]) = match &shown {
                    Some((raster, at)) => (
                        ClipBitmap::color(raster.width(), raster.height(), &rgba(raster)?),
                        *at,
                    ),
                    None => (ClipBitmap::color(width, height, &[]), [0, 0]),
                };
                if let Some((content, lost)) =
                    layers::content_out(self.arena, entity, info.style.offset, self.dpi)
                {
                    let correction = matches!(content, ClipContent::Correction(_));
                    let (native, studio_lost) = native_outcome(&content);
                    let outcome = if native == Outcome::Native {
                        native
                    } else if correction || shown.is_none() {
                        Outcome::SueOnly
                    } else {
                        Outcome::Live
                    };
                    (
                        ClipLayer::generated(&info.name, content, x, y, pixels),
                        outcome,
                        lost || studio_lost,
                    )
                } else {
                    // A layer kind Clip Studio has no place for (an image
                    // material, a kind from a newer Sue): what it shows.
                    shown.as_ref()?;
                    (
                        ClipLayer::raster(&info.name, x, y, pixels),
                        Outcome::Flattened,
                        false,
                    )
                }
            }
        };
        let blend = info.style.blend;
        layer.composite = composite_of(if blend == BlendMode::Through {
            BlendMode::Normal
        } else {
            blend
        });
        self.style(info, &mut layer);
        Some((layer, outcome, lost))
    }

    /// `layer`'s mask, as a one channel bitmap where it sits.
    fn mask(
        &self,
        info: &doc::LayerInfo,
        layer: &ClipLayer,
        original: Option<&mut ClipLayer>,
    ) -> Option<ClipMask> {
        let mask = doc::mask_of(self.arena, info.id)?;
        let raster = doc::raster(self.arena, mask)?;
        let at = doc::mask_offset(self.arena, info.id)?;
        if let Some(original) = original
            && unchanged_mask(original, raster, at)
            && let Some(mut kept) = original.mask.take()
        {
            for (axis, value) in kept.offset.iter_mut().enumerate() {
                *value = value
                    .saturating_add(original.offset[axis])
                    .saturating_sub(layer.offset[axis]);
            }
            return Some(kept);
        }
        let (w, h) = (raster.width(), raster.height());
        let mut values = Vec::with_capacity(w as usize * h as usize);
        for y in 0..i64::from(h) {
            for x in 0..i64::from(w) {
                values.push(unit_byte(doc::cover(raster, x, y)));
            }
        }
        Some(ClipMask {
            offset: [
                at[0].saturating_sub(layer.offset[0]),
                at[1].saturating_sub(layer.offset[1]),
            ],
            offscreen_offset: [0, 0],
            bitmap: ClipBitmap::gray(w, h, &values, false),
        })
    }
}

/// `picture` as a [`ClipDocument`], and what became of each layer.
///
/// # Errors
/// When the picture has no size.
pub fn document(arena: &Arena, picture: EntityId) -> Result<(ClipDocument, Report), String> {
    document_at(arena, picture, None)
}

pub(super) fn document_at(
    arena: &Arena,
    picture: EntityId,
    playhead: Option<u32>,
) -> Result<(ClipDocument, Report), String> {
    // A .clip has no World Space cameras: a layer shows what they see.
    let still = crate::three::world::still(arena, picture, playhead)?;
    let (arena, stills) = still
        .as_ref()
        .map_or((arena, &[][..]), |still| (&still.arena, &still.pictures));
    let entity = arena
        .get_by_id(picture)
        .map_err(|_| tr!("this-picture-has-no-size"))?;
    let [width, height] = picture::size(entity).ok_or_else(|| tr!("this-picture-has-no-size"))?;
    let stack = doc::layers(arena, picture);
    let dpi = entity
        .property(picture::DPI)
        .and_then(sue_core::Value::as_f64)
        .unwrap_or(72.0);
    let mut writing = Writing {
        arena,
        picture,
        stills,
        size: [width, height],
        dpi,
        report: Report::default(),
        paths: Vec::new(),
        all_kept: true,
        remade: Vec::new(),
    };
    let kept_canvas = kept(entity, "picture");
    let (mut doc, kept_parts) = match kept_canvas
        .filter(|foreign| foreign.unchanged(&print::picture(entity)))
        .and_then(|foreign| keep::picture_and_print(&foreign.data).ok())
    {
        Some(kept) => kept,
        None => {
            writing.report.canvas_dropped = kept_canvas.is_some();
            (ClipDocument::new(width, height, dpi), None)
        }
    };
    doc.dpi = dpi;
    doc.root.children = writing.layers(&stack, None, &mut Vec::new());
    // What belongs to the picture as a whole: while Sue makes of it what
    // it made when the file was opened, it goes back as the file held it;
    // otherwise Sue's model says it.
    super::timing::guides::update(&mut doc, arena, picture);
    let parts = extras::parts(&doc, arena, picture, &writing.paths);
    let unchanged = kept_parts == Some(parts.print());
    if let Some(start) = parts.timing_line {
        writing.report.timing_loss = parts.lines[start..]
            .iter()
            .any(|line| line.approximated || line.outcome == Outcome::LeftOut);
    }
    let timeline = parts.timing_line.filter(|_| !unchanged);
    if unchanged {
        // Guides, scale marks and other unsupported settings do not
        // change the encoded parts. Their omission still needs reporting.
        writing.report.parts.extend(
            parts
                .lines
                .iter()
                .filter(|line| line.approximated || line.outcome == Outcome::LeftOut)
                .cloned(),
        );
        // A layer written again holds none of them: what hangs on it
        // goes back on it.
        parts.put_on(&mut doc, &writing.remade);
    } else {
        writing.report.parts = parts.lines.clone();
        parts.put(&mut doc);
    }
    super::relight::write(arena, &mut doc, &writing.paths, &mut writing.report);
    // Never bake a cel's exposure into a live layer's visibility. The
    // playhead changes only the preview. Keep a foreign file's preview
    // untouched when there is no editable timeline or no new frame.
    if (!(unchanged && writing.all_kept) || playhead.is_some() && doc.timeline.is_some())
        && let Some(preview) = extras::preview(&mut doc, arena, picture, playhead)
    {
        doc.preview = Some(preview);
    }
    // Sue's own style is in the layers now: no hidden copy of the project.
    doc.sue = None;
    let conflict = entity
        .property(super::timing::CONFLICT)
        .and_then(sue_core::Value::as_bool)
        == Some(true);
    super::timing::reconcile(&mut doc, &mut writing.report, timeline, conflict);
    Ok((doc, writing.report))
}
