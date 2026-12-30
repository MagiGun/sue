//! Photoshop documents in and out of a picture with their layers kept:
//! Export as `.psd` / `.psb` and File, Import, Image as Separate Layers.

#[cfg(test)]
mod coverage;
mod planes;

use sue_core::txn::{Relate, SpawnEntity};
use sue_core::{
    Arena, CHILD, Depth, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Relation,
};
use sue_io::press::Separation;
use sue_io::psd::{PixelBudget, Psd, PsdFeatures, PsdKind, PsdLayer, blend_key, blend_name};
use sue_model::BlendMode;
use sue_model::class;
use sue_model::picture::{self, LayerKind};

use crate::composite::{FrameView, RenderOptions, flatten_view};
use crate::doc::{self, Edit, MEMBER};

/// `picture` as a Photoshop document: every layer and folder as it stacks
/// (drafts left out, masks as separate channels, paper as a filled
/// layer), each cut to where it has pixels.
#[must_use]
pub fn to_psd(arena: &Arena, picture: EntityId) -> Option<Psd> {
    document(arena, picture, None).ok().map(|(psd, _)| psd)
}

/// A layered PSD or PSB at the picture's print resolution and which
/// kinds of live settings cannot be carried across.
///
/// # Errors
/// If the picture has a World Space camera, a raster or mask cannot be
/// written, or the picture is too large.
pub fn encode(
    arena: &Arena,
    picture: EntityId,
    big: bool,
) -> Result<(Vec<u8>, PsdFeatures), String> {
    encode_at(arena, picture, big, None, None)
}

/// Like [`encode`], with a zero-based playhead for the merged image and
/// the layer visibility recorded in a still Photoshop document, and in
/// CMYK when a `press` is given.
///
/// # Errors
/// As for [`encode`].
pub fn encode_at(
    arena: &Arena,
    picture: EntityId,
    big: bool,
    playhead: Option<u32>,
    press: Option<&Separation>,
) -> Result<(Vec<u8>, PsdFeatures), String> {
    let (document, features) = document(arena, picture, playhead)?;
    let dpi = arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(picture::DPI))
        .and_then(sue_core::Value::as_f64)
        .filter(|value| value.is_finite() && *value > 0.0);
    let bytes = sue_io::psd::encode_psd_for(&document, big, dpi, press)?;
    Ok((bytes, features))
}

#[derive(Default)]
struct Output {
    layers: Vec<PsdLayer>,
    budget: PixelBudget,
    features: PsdFeatures,
}

fn document(
    arena: &Arena,
    picture: EntityId,
    playhead: Option<u32>,
) -> Result<(Psd, PsdFeatures), String> {
    let [width, height] = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .ok_or_else(|| tr!("this-picture-has-no-size"))?;
    let stack = doc::layers(arena, picture);
    // The merged preview can show the shot, but reopening the layer
    // records would replace it with an empty camera and raw sources.
    if stack
        .iter()
        .any(|info| crate::three::world::is_world(arena, info.id))
    {
        return Err(tr!("world-layered-export"));
    }
    let mut out = Output::default();
    out.budget.reserve(width, height, 4)?;
    let options = RenderOptions {
        paper: true,
        drafts: false,
    };
    let view = crate::anim::setup::poster_view(arena, picture, playhead);
    let (merged, merged_fine) = flatten_view(arena, picture, options, view.as_ref())
        .and_then(|tile| parts(&tile))
        .ok_or_else(|| tr!("this-picture-has-no-size"))?;
    emit(
        arena,
        picture,
        &stack,
        None,
        [width, height],
        view.as_ref(),
        &mut out,
    )?;
    Ok((
        Psd {
            width,
            height,
            layers: out.layers,
            merged,
            deep: crate::depth::is_deep(arena, picture),
            merged_fine,
            inks: None,
        },
        out.features,
    ))
}

/// A raster's bytes, and what 16 bits hold beyond them (empty for none).
fn parts(raster: &RasterTile2D) -> Option<(Vec<u8>, Vec<i8>)> {
    let fine = raster.fine().map(<[i8]>::to_vec).unwrap_or_default();
    Some((raster.bytes()?.to_vec(), fine))
}

/// The records of the layers whose folder is `parent`, bottom first.
fn emit(
    arena: &Arena,
    picture: EntityId,
    stack: &[doc::LayerInfo],
    parent: Option<EntityId>,
    size: [u32; 2],
    view: Option<&FrameView>,
    out: &mut Output,
) -> Result<(), String> {
    for info in stack
        .iter()
        .filter(|info| doc::folder_of(arena, info.id) == parent)
    {
        if info.style.draft {
            out.features.other = true;
            continue;
        }
        let entity = arena
            .get_by_id(info.id)
            .map_err(|error| error.to_string())?;
        let effects = !crate::effects::Effects::of(entity, 72.0).is_plain();
        out.features.effects |= effects;
        out.features.relight |=
            entity.property("shade.version").is_some() || entity.property("shade.source").is_some();
        out.features.other |= matches!(info.style.blend, BlendMode::GlowDodge | BlendMode::AddGlow);
        let off_frame = view.is_some_and(|frame| frame.hidden.contains(&info.id));
        let active = view.filter(|_| !off_frame);
        let mut layer = if doc::is_folder(arena, info.id) {
            out.layers
                .push(PsdLayer::folder("</Layer group>", PsdKind::FolderEnd));
            // Hide the group only. Revealing that folder cel restores
            // each child's original visibility.
            emit(arena, picture, stack, Some(info.id), size, active, out)?;
            let mut folder = PsdLayer::folder(
                &info.name,
                PsdKind::FolderOpen {
                    open: doc::is_open(arena, info.id),
                },
            );
            let blend = doc::folder_blend(arena, info.id);
            folder.blend = if blend == BlendMode::Through {
                *b"pass"
            } else {
                blend_key(&camel(blend))
            };
            folder
        } else if entity.class() == doc::CORRECTION {
            out.features.adjustments = true;
            continue;
        } else {
            if entity.class() == doc::TEXT {
                out.features.text = true;
            } else if entity.class() != class::LAYER && info.kind != LayerKind::Paper {
                out.features.shapes = true;
            }
            let mut raster =
                poster_raster(arena, picture, info, size, active, effects, &mut out.budget)?;
            raster.blend = blend_key(&camel(info.style.blend));
            raster
        };
        layer.opacity = unit_byte(
            active
                .and_then(|frame| frame.opacity_of(info.id))
                .unwrap_or(info.style.opacity),
        );
        layer.visible = info.style.visible && !off_frame;
        layer.clip = info.style.clip;
        layer.locked = picture::is_locked(entity);
        layer.alpha_locked = picture::is_alpha_locked(entity);
        if layer.mask.is_none() {
            layer.mask = planes::mask_out(arena, info.id, &mut out.budget)?;
        }
        out.layers.push(layer);
    }
    Ok(())
}

// Keep an integer move lossless, including pixels outside the page.
// For rotations, scaled layers, pin bends and keyed 3D cameras, bake
// one canvas-sized color plane and a separate transformed mask.
fn poster_raster(
    arena: &Arena,
    picture: EntityId,
    info: &doc::LayerInfo,
    [width, height]: [u32; 2],
    view: Option<&FrameView>,
    effects: bool,
    budget: &mut PixelBudget,
) -> Result<PsdLayer, String> {
    let mut delta = [0, 0];
    let failed = || tr!("psd-layer-failed", name = info.name);
    if let Some(frame) = view {
        let warp = frame.warp(arena, info.id);
        let pins = frame.pins.iter().any(|(id, _)| *id == info.id);
        let camera = frame.view_3d(info.id).is_some() || frame.figure(info.id).is_some();
        if let Some([a, b, c, d, x, y]) = warp
            && [a, b, c, d] == [1., 0., 0., 1.]
            && x.fract() == 0.
            && y.fract() == 0.
            && !pins
            && !camera
            && !effects
            && doc::mask_of(arena, info.id).is_none()
            && info.kind == LayerKind::Raster
        {
            delta = [x, y].map(|v| v as i64);
        } else if (warp.is_some() || pins || camera)
            && matches!(info.kind, LayerKind::Raster | LayerKind::Paper)
        {
            budget.reserve(width, height, 4)?;
            let masked = doc::mask_of(arena, info.id).is_some();
            if masked {
                budget.reserve(width, height, 1)?;
            }
            let (rgba, mask) = if crate::depth::is_deep(arena, picture) {
                posed::<u16>(arena, picture, info.id, frame, [width, height], masked)
            } else {
                posed::<u8>(arena, picture, info.id, frame, [width, height], masked)
            }
            .ok_or_else(failed)?;
            let mut layer = trimmed(&info.name, &rgba, [0, 0]).ok_or_else(failed)?;
            if let Some((pixels, fine)) = mask.as_ref().and_then(parts) {
                layer.mask = Some(sue_io::psd::PsdMask {
                    left: 0,
                    top: 0,
                    width,
                    height,
                    pixels,
                    fine,
                    outside: 0,
                    enabled: doc::mask_on(arena, info.id),
                    linked: doc::mask_linked(arena, info.id),
                });
            }
            return Ok(layer);
        }
    }
    let mut layer = pixels_of(arena, picture, info, [width, height], effects).ok_or_else(failed)?;
    budget.reserve(layer.width, layer.height, 4)?;
    let moved = |x: i32, offset: i64| {
        i64::from(x)
            .checked_sub(offset)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| tr!("psd-offset"))
    };
    layer.left = moved(layer.left, delta[0])?;
    layer.top = moved(layer.top, delta[1])?;
    Ok(layer)
}

/// A layer where `frame` puts it, on the whole page, and its mask when it
/// has one.
fn posed<S: Depth>(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    frame: &FrameView,
    [width, height]: [u32; 2],
    masked: bool,
) -> Option<(RasterTile2D, Option<RasterTile2D>)> {
    let area = width as usize * height as usize;
    let mut rgba = vec![S::ZERO; area * 4];
    let mut mask = masked.then(|| vec![S::ZERO; area]);
    frame.poster_planes(arena, picture, layer, &mut rgba, mask.as_deref_mut())?;
    let mask = match mask {
        Some(gray) => Some(S::raster(width, height, PixelFormat::Gray8, gray).ok()?),
        None => None,
    };
    let rgba = S::raster(width, height, PixelFormat::Rgba8, rgba).ok()?;
    Some((rgba, mask))
}

/// What `layer` of `picture`, a layer of no pixels of its own (a fill,
/// a gradient, an image material), shows by itself as pixels, and where
/// their top left corner sits; its opacity, mode and mask are left to
/// the caller. `None` for one that shows nothing (a correction) or
/// cannot be drawn. Shared by the `.psd` and `.clip` exports.
#[must_use]
pub fn shown_alone(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
) -> Option<(RasterTile2D, [i64; 2])> {
    let mut alone = arena.clone();
    // Rasterize refuses a locked layer; its look does not depend on it.
    let mut unlock = sue_core::txn::SetProperty::new(layer, picture::LOCKED, false);
    sue_core::ReversibleTransaction::apply(&mut unlock, &mut alone).ok()?;
    if crate::movie::of_layer(arena, layer).is_some() {
        // A still of it: the first picture, wherever the movie starts.
        let mut still = sue_core::txn::SetExtension::remove(
            picture,
            <sue_model::Sequence as sue_core::ComponentType>::NAME,
        );
        sue_core::ReversibleTransaction::apply(&mut still, &mut alone).ok()?;
    }
    let (mut edit, id) = doc::rasterize_any(&alone, picture, layer).ok()?;
    sue_core::ReversibleTransaction::apply(&mut edit, &mut alone).ok()?;
    let entity = alone.get_by_id(id).ok()?;
    let at = [picture::X, picture::Y].map(|key| {
        entity
            .property(key)
            .and_then(sue_core::Value::as_i64)
            .unwrap_or(0)
    });
    Some((doc::raster(&alone, id)?.clone(), at))
}

/// A layer's pixels, cut to where it is not clear.
fn pixels_of(
    arena: &Arena,
    picture_id: EntityId,
    info: &doc::LayerInfo,
    size: [u32; 2],
    effects: bool,
) -> Option<PsdLayer> {
    let entity = arena.get_by_id(info.id).ok()?;
    let drawn = || {
        shown_alone(arena, picture_id, info.id)
            .filter(|(raster, _)| raster.format() == PixelFormat::Rgba8)
    };
    let (raster, origin) = match info.kind {
        LayerKind::Raster if effects => drawn()?,
        LayerKind::Raster => {
            let raster = doc::raster(arena, info.id)?;
            let pixels = match raster.format() {
                PixelFormat::Rgba8 => return trimmed(&info.name, raster, info.style.offset),
                PixelFormat::Gray8 => raster
                    .bytes()?
                    .iter()
                    .flat_map(|v| [*v, *v, *v, 255])
                    .collect(),
                PixelFormat::RgbaF32 => raster
                    .f32_samples()?
                    .iter()
                    .copied()
                    .map(unit_byte)
                    .collect(),
            };
            let (width, height) = (raster.width(), raster.height());
            let rgba = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels).ok()?;
            (rgba, info.style.offset)
        }
        LayerKind::Paper => {
            let rgb = picture::paper_color(entity)
                .to_space(sue_core::ColorSpace::Srgb)
                .rgb;
            let [r, g, b] = rgb.map(unit_byte);
            let pixels = [r, g, b, 255].repeat((size[0] * size[1]) as usize);
            let rgba =
                RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels).ok()?;
            (rgba, [0, 0])
        }
        // A fill, a gradient or an image material: as it looks. A
        // correction shows nothing of its own and is left out.
        LayerKind::Other => drawn()?,
    };
    trimmed(&info.name, &raster, origin)
}

fn trimmed(name: &str, raster: &RasterTile2D, [x, y]: [i64; 2]) -> Option<PsdLayer> {
    let (width, height) = (raster.width(), raster.height());
    let pixels = raster.bytes()?;
    // Cut to the pixels that show.
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
    for row in 0..height {
        for column in 0..width {
            if pixels[((row * width + column) * 4 + 3) as usize] > 0 {
                x0 = x0.min(column);
                y0 = y0.min(row);
                x1 = x1.max(column + 1);
                y1 = y1.max(row + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return Some(PsdLayer::pixels(name, 0, 0, 0, 0, Vec::new()));
    }
    let (pixels, fine) = parts(&raster.cut([x0, y0, x1 - x0, y1 - y0])?)?;
    let mut layer = PsdLayer::pixels(
        name,
        i32::try_from(x.checked_add(i64::from(x0))?).ok()?,
        i32::try_from(y.checked_add(i64::from(y0))?).ok()?,
        x1 - x0,
        y1 - y0,
        pixels,
    );
    layer.fine = fine;
    Some(layer)
}

/// The edit that adds the layers and folders of `psd` to `picture` right
/// above `below` (or on top), each layer the picture's size with its
/// pixels where the document put them. The exact inks of a CMYK document
/// come along.
///
/// # Errors
/// If the document has no layers or the picture has no size.
pub fn import(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    psd: &Psd,
) -> Result<Edit, String> {
    // A picture being made in the same edit takes the document's size.
    let [width, height] = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .unwrap_or([psd.width, psd.height]);
    if width == 0 || height == 0 {
        return Err(tr!("the-picture-has-no-size"));
    }
    // A picture being made takes the document's depth as well.
    let deep = arena.get_by_id(picture).map_or(psd.deep, picture::is_deep);
    // The merged-only case borrows its pixels just as each layer does.
    let background;
    let records = if psd.layers.is_empty() {
        background = PsdLayer::pixels(
            &tr!("psd-background"),
            0,
            0,
            psd.width,
            psd.height,
            Vec::new(),
        );
        std::slice::from_ref(&background)
    } else {
        psd.layers.as_slice()
    };
    let mut budget = PixelBudget::default();
    let stack = doc::layers(arena, picture);
    let at = below.and_then(|id| stack.iter().position(|layer| layer.id == id));
    let mut low = match at {
        Some(index) => Some(stack[index].order.clone()),
        None => stack.last().map(|layer| layer.order.clone()),
    };
    let high = at
        .and_then(|index| stack.get(index + 1))
        .map(|layer| layer.order.clone());
    let mut next_key = || {
        let key = match (&low, &high) {
            (Some(low), Some(high)) if high > low => OrderKey::between(Some(low), Some(high)),
            (low, _) => OrderKey::between(low.as_ref(), None),
        };
        low = Some(key.clone());
        key
    };
    let outer = below.and_then(|below| doc::folder_of(arena, below));
    let mut edit = Edit::new(tr!("import-layers"));
    // The folders open while walking up: their members so far.
    let mut open: Vec<Vec<EntityId>> = vec![Vec::new()];
    for record in records {
        if record.kind == PsdKind::FolderEnd {
            open.push(Vec::new());
            continue;
        }
        let pixels = if psd.layers.is_empty() {
            (&psd.merged, &psd.merged_fine)
        } else {
            (&record.pixels, &record.fine)
        };
        let samples = planes::Samples::new(pixels.0, pixels.1, deep);
        let (entity, mask) = planes::layer_in(record, samples, [width, height], &mut budget)?;
        let id = entity.id();
        edit = edit.then(
            SpawnEntity::new(entity)
                .with_relation(Relation::new(picture, CHILD, id).ordered(next_key())),
        );
        if let Some(mask) = mask {
            let relation = Relation::new(id, doc::MASK, mask.id());
            edit = edit.then(SpawnEntity::new(mask).with_relation(relation));
        }
        if matches!(record.kind, PsdKind::FolderOpen { .. }) && open.len() > 1 {
            for member in open.pop().unwrap_or_default() {
                edit = edit.then(Relate::new(Relation::new(id, MEMBER, member)));
            }
        }
        if let Some(list) = open.last_mut() {
            list.push(id);
        }
    }
    // What is left at the top goes in the folder of `below`.
    if let Some(outer) = outer {
        for remaining in open.concat() {
            edit = edit.then(Relate::new(Relation::new(outer, MEMBER, remaining)));
        }
    }
    if let Some(inks) = &psd.inks
        && let Some(add) = crate::inks::add(arena, picture, &inks.exact)
    {
        edit = edit.then(add);
    }
    Ok(edit)
}

/// 0 to 1 as 0 to 255.
fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A blend mode as `ColorDodge` (Photoshop keys are looked up this way).
fn camel(mode: BlendMode) -> String {
    mode.name()
        .split('-')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

/// `ColorDodge` as a blend mode (`Normal` for names Sue has no mode for).
fn from_camel(name: &str) -> BlendMode {
    let mut kebab = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && index > 0 {
            kebab.push('-');
        }
        kebab.push(c.to_ascii_lowercase());
    }
    BlendMode::from_name_or_normal(&kebab)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::ReversibleTransaction;
    use sue_core::txn::SetProperty;

    #[test]
    fn a_picture_goes_out_as_psd_and_back_with_its_layers_and_folders() {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&doc::NewPicture {
            name: "Page".to_owned(),
            width: 8,
            height: 6,
            ..doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        // An ink layer with a dot, multiplied, in a folder.
        let top = doc::layers(&arena, picture).last().map(|layer| layer.id);
        let mut pixels = vec![0_u8; 8 * 6 * 4];
        pixels[(2 * 8 + 3) * 4..][..4].copy_from_slice(&[10, 20, 30, 255]);
        let raster = RasterTile2D::from_bytes(8, 6, PixelFormat::Rgba8, pixels).unwrap();
        let (spawn, ink) =
            doc::add_layer_pixels(&arena, picture, top, "Ink".to_owned(), raster).unwrap();
        let mut edit = Edit::new("Ink")
            .then(spawn)
            .then(SetProperty::new(ink, picture::BLEND, "multiply"))
            .then(SetProperty::new(ink, picture::OPACITY, 0.5));
        edit.apply(&mut arena).unwrap();
        let (mut edit, _) = doc::new_folder(&arena, picture, Some(ink), true);
        edit.apply(&mut arena).unwrap();

        let psd = to_psd(&arena, picture).unwrap();
        let kinds: Vec<PsdKind> = psd.layers.iter().map(|layer| layer.kind).collect();
        assert!(kinds.contains(&PsdKind::FolderEnd));
        let dot = psd.layers.iter().find(|layer| layer.name == "Ink").unwrap();
        assert_eq!(
            (dot.left, dot.top, dot.width, dot.height),
            (3, 2, 1, 1),
            "cut to the dot"
        );
        assert_eq!(&dot.blend, b"mul ");
        assert_eq!(dot.opacity, 128);
        let bytes = sue_io::psd::encode_psd(&psd, false).unwrap();
        let back = sue_io::psd::decode_psd(&bytes).unwrap();

        // Into a fresh picture: the same layers, folder and style.
        let mut other = Arena::new();
        let (mut edit, fresh) = doc::create(&doc::NewPicture {
            name: "Fresh".to_owned(),
            width: 8,
            height: 6,
            ..doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut other).unwrap();
        let before = doc::layers(&other, fresh).len();
        let mut edit = import(&other, fresh, None, &back).unwrap();
        edit.apply(&mut other).unwrap();
        let after = doc::layers(&other, fresh);
        let ink = after.iter().find(|layer| layer.name == "Ink").unwrap();
        assert_eq!(ink.style.blend, BlendMode::Multiply);
        assert!((ink.style.opacity - 128.0 / 255.0).abs() < 1e-3);
        let folder = doc::folder_of(&other, ink.id).expect("in its folder");
        assert!(doc::is_folder(&other, folder));
        let pixels = doc::raster(&other, ink.id).unwrap().bytes().unwrap();
        assert_eq!(&pixels[(2 * 8 + 3) * 4..][..4], &[10, 20, 30, 255]);
        assert!(after.len() > before);
        edit.revert(&mut other).unwrap();
        assert_eq!(
            doc::layers(&other, fresh).len(),
            before,
            "undo takes them away"
        );
    }

    /// A fill and a gradient layer go out as they look; a correction,
    /// which shows nothing of its own, is left out.
    #[test]
    fn fill_and_gradient_layers_go_out_as_they_look() {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&doc::NewPicture {
            name: "Page".to_owned(),
            width: 8,
            height: 6,
            ..doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, fill) = doc::new_fill_layer(
            &arena,
            picture,
            None,
            "Fill",
            sue_core::Color::srgb8(10, 200, 30),
        );
        edit.apply(&mut arena).unwrap();
        SetProperty::new(fill, picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        let gradient = doc::Gradient::two(
            [[0.0, 0.0], [8.0, 0.0]],
            [[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]],
            false,
        );
        let (mut edit, _) = doc::new_gradient_layer(&arena, picture, None, "Ramp", gradient);
        edit.apply(&mut arena).unwrap();
        let (mut edit, _) = doc::new_correction(&arena, picture, None, "Invert", "invert");
        edit.apply(&mut arena).unwrap();
        let psd = to_psd(&arena, picture).unwrap();
        let names: Vec<&str> = psd.layers.iter().map(|layer| layer.name.as_str()).collect();
        assert!(!names.contains(&"Invert"), "{names:?}");
        let fill = psd
            .layers
            .iter()
            .find(|layer| layer.name == "Fill")
            .unwrap();
        assert_eq!((fill.width, fill.height), (8, 6), "locked, still drawn");
        assert!(
            fill.pixels
                .chunks(4)
                .all(|pixel| pixel == [10, 200, 30, 255])
        );
        let ramp = psd
            .layers
            .iter()
            .find(|layer| layer.name == "Ramp")
            .unwrap();
        assert_eq!((ramp.width, ramp.height), (8, 6));
        assert!(ramp.pixels[0] < ramp.pixels[(8 - 1) * 4], "dark to light");
    }

    /// Moving a mask changes the flattened preview but keeps all the
    /// underlying ink and a separate editable mask on export.
    #[test]
    fn a_gray_mask_and_its_position_stay_independent_from_the_ink() {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&doc::NewPicture {
            name: "Page".to_owned(),
            width: 8,
            height: 2,
            paper: None,
            ..doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let raster =
            RasterTile2D::from_bytes(8, 2, PixelFormat::Rgba8, [0, 0, 0, 255].repeat(16)).unwrap();
        let (mut spawn, ink) =
            doc::add_layer_pixels(&arena, picture, None, "Ink".to_owned(), raster).unwrap();
        spawn.apply(&mut arena).unwrap();
        let (mut edit, mask) =
            doc::new_mask(&arena, ink, |x, _| if x < 4 { 1.0 } else { 0.0 }).unwrap();
        edit.apply(&mut arena).unwrap();
        let alpha = |arena: &Arena, left| {
            let psd = to_psd(arena, picture).unwrap();
            let layer = psd.layers.iter().find(|layer| layer.name == "Ink").unwrap();
            assert_eq!(layer.pixels, [0, 0, 0, 255].repeat(16));
            let mask = layer.mask.as_ref().unwrap();
            assert_eq!((mask.left, mask.top), (left, 0));
            assert_eq!(mask.pixels, [255, 255, 255, 255, 0, 0, 0, 0].repeat(2));
            psd.merged
                .as_chunks::<4>()
                .0
                .iter()
                .take(8)
                .map(|pixel| pixel[3])
                .collect::<Vec<_>>()
        };
        assert_eq!(alpha(&arena, 0), [255, 255, 255, 255, 0, 0, 0, 0]);
        SetProperty::new(mask, picture::X, 2_i64)
            .apply(&mut arena)
            .unwrap();
        assert_eq!(alpha(&arena, 2), [0, 0, 255, 255, 255, 255, 0, 0]);
    }
    #[test]
    fn blend_names_go_both_ways() {
        for mode in [
            BlendMode::Normal,
            BlendMode::ColorDodge,
            BlendMode::LinearLight,
            BlendMode::Luminosity,
        ] {
            assert_eq!(from_camel(&camel(mode)), mode);
        }
    }
}
