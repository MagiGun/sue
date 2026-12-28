//! Fills and selections by area: the flood mask, the bucket, lasso
//! fill, auto select and gradients.
//!
//! What a fill looks at is what the canvas shows at the frame shown (an
//! animation's other cels stay out of it); where it lays its color is
//! [`AreaTarget`]: the editing layer, or its mask while the mask is being
//! edited, and the transparent color clears instead of painting.

use egui::Pos2;
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

use crate::color;
use crate::composite::FrameView;
use crate::doc;
use crate::fill;
use crate::select::{Op, Selection};
use crate::studio::SuePaint;
use crate::tools::SubTool;

/// Where a fill, a lasso fill or a gradient lays its color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AreaTarget {
    /// The raster written: the editing layer, or its mask.
    pub(crate) id: EntityId,
    /// Where the raster's top left sits in the picture.
    pub(crate) offset: [i64; 2],
    /// The color laid (sRGB 0 to 1); `None` clears (the transparent
    /// color, or hiding on a mask).
    pub(crate) color: Option<[f32; 3]>,
    /// The layer's alpha is kept (Lock Transparent Pixels).
    pub(crate) alpha_lock: bool,
    /// The raster is the layer's mask.
    pub(crate) mask: bool,
}

/// The pixels of raster `id` laid at `offset` on a picture of `size`
/// (straight RGBA8), clear around them.
fn placed(
    arena: &Arena,
    id: EntityId,
    offset: [i64; 2],
    size: [u32; 2],
) -> Option<std::borrow::Cow<'_, [u8]>> {
    let raster = doc::raster(arena, id)?;
    let (width, height) = (raster.width(), raster.height());
    // A gray mask reads as white whose alpha is how much shows.
    let bytes: std::borrow::Cow<'_, [u8]> = if raster.format() == sue_core::PixelFormat::Gray8 {
        raster
            .bytes()?
            .iter()
            .flat_map(|value| [u8::MAX, u8::MAX, u8::MAX, *value])
            .collect::<Vec<u8>>()
            .into()
    } else {
        raster.bytes()?.into()
    };
    if offset == [0, 0] && [width, height] == size {
        return Some(bytes);
    }
    let mut out = vec![0_u8; size[0] as usize * size[1] as usize * 4];
    for y in 0..height {
        let py = i64::from(y) + offset[1];
        if py < 0 || py >= i64::from(size[1]) {
            continue;
        }
        for x in 0..width {
            let px = i64::from(x) + offset[0];
            if px < 0 || px >= i64::from(size[0]) {
                continue;
            }
            let from = ((y * width + x) * 4) as usize;
            let to = ((py as u32 * size[0] + px as u32) * 4) as usize;
            out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
        }
    }
    Some(out.into())
}

/// `true` if pixel `b` of `reference` (straight RGBA8) is like pixel `a`
/// within `tolerance` (0 to 1), compared premultiplied as a fill compares.
fn like(reference: &[u8], a: usize, b: usize, tolerance: f32) -> bool {
    let premultiplied = |index: usize| {
        reference.get(index * 4..index * 4 + 4).map(|p| {
            let alpha = u32::from(p[3]);
            [
                u32::from(p[0]) * alpha / 255,
                u32::from(p[1]) * alpha / 255,
                u32::from(p[2]) * alpha / 255,
                alpha,
            ]
        })
    };
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    match (premultiplied(a), premultiplied(b)) {
        (Some(a), Some(b)) => a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= limit),
        _ => false,
    }
}

impl SuePaint {
    /// Where a fill lays its color now, or why it cannot: the editing
    /// layer, or its mask while Edit Mask is on. On a mask any color
    /// shows the layer and the transparent color hides it, as brushes do
    /// there.
    pub(crate) fn area_target(&self, arena: &Arena) -> Result<AreaTarget, String> {
        let info = self.mask_paintable(arena)?;
        let clear = self.transparent;
        let editing_mask = self.doc().is_some_and(|doc| doc.mask_edit);
        if editing_mask && let Some(mask) = doc::mask_of(arena, info.id) {
            return Ok(AreaTarget {
                id: mask,
                offset: doc::mask_offset(arena, info.id).unwrap_or(info.style.offset),
                color: (!clear).then_some([1.0; 3]),
                alpha_lock: false,
                mask: true,
            });
        }
        Ok(AreaTarget {
            id: info.id,
            offset: info.style.offset,
            color: (!clear).then(|| color::unit(self.drawing_color())),
            alpha_lock: info.alpha_locked,
            mask: false,
        })
    }

    /// What the frame shown shows of an animation (its cels, and the
    /// layers its keyframes move or fade), while the timeline is on;
    /// `None` for a still picture.
    pub(crate) fn frame_view(&self, arena: &Arena) -> Option<FrameView> {
        let doc = self.doc()?;
        if !self.timeline_on {
            return self.static_world_view(arena);
        }
        // A 2D camera crops the picture, while a 3D camera changes the
        // painted silhouette that picks, drops and fill references see.
        let mut view = crate::anim::frame_view(arena, doc.picture, doc.frame, None, Some(false))
            .or_else(|| self.static_world_view(arena))?;
        (view.world_edit, view.world_place) = self.world_canvas_state(arena);
        Some(view)
    }

    /// What Fill and Auto Select look at, as straight RGBA8 picture
    /// pixels: the editing layer (or the mask being edited) alone, or the
    /// layers `sub` refers to as the frame shown shows them.
    pub(in crate::canvas) fn fill_reference(
        &self,
        sub: &SubTool,
        size: [u32; 2],
        arena: &Arena,
    ) -> Option<Vec<u8>> {
        let picture_id = self.picture()?;
        let refer = sub.referred();
        if refer == fill::Refer::Editing {
            return match self.area_target(arena) {
                Ok(target) if target.mask => {
                    placed(arena, target.id, target.offset, size).map(|p| p.into_owned())
                }
                _ => self.layer_on_picture(arena, size),
            };
        }
        let closing =
            sub.tool == crate::tools::Tool::Fill && sub.mode == crate::tools::CLOSE_AND_FILL;
        let mut exclude = sub.exclude;
        // When recoloring flats, the editing layer supplies the target
        // colors. The chosen ink layers still define the boundaries.
        if closing && sub.close_target != fill::Target::All {
            exclude.editing = true;
        }
        let picked = self
            .doc()
            .map(|doc| doc.picked.as_slice())
            .unwrap_or_default();
        let paths = self.fill_vector_path && sub.tool == crate::tools::Tool::Fill;
        // Static vector paths omit animation transforms and hidden
        // cels. Keep the displayed frame as the lasso's reference.
        let frame = if closing || sub.leftover_pen() || !paths {
            self.frame_view(arena)
        } else {
            None
        };
        if paths && frame.is_none() {
            return crate::vector::path_reference(
                arena,
                picture_id,
                size,
                self.layer(),
                picked,
                refer,
                exclude,
            );
        }
        fill::reference_in(
            arena,
            picture_id,
            size,
            self.layer(),
            picked,
            refer,
            exclude,
            frame.as_ref(),
        )
    }

    /// The area a flood fill from each of `seeds` (picture pixels)
    /// reaches together, as a picture-sized mask; `clip` keeps it inside
    /// the selection (a fill does, Auto Select makes the next selection).
    /// A seed inside the area already taken adds nothing.
    pub(in crate::canvas) fn flood_mask(
        &self,
        seeds: &[[f32; 2]],
        sub: &SubTool,
        size: [u32; 2],
        arena: &Arena,
        clip: bool,
    ) -> Option<Vec<u8>> {
        let inside = |p: &&[f32; 2]| {
            p[0] >= 0.0 && p[1] >= 0.0 && p[0] < size[0] as f32 && p[1] < size[1] as f32
        };
        let seeds: Vec<[u32; 2]> = seeds
            .iter()
            .filter(inside)
            .map(|p| [p[0] as u32, p[1] as u32])
            .collect();
        if seeds.is_empty() {
            return None;
        }
        let reference = self.fill_reference(sub, size, arena)?;
        let settings = sub.area();
        // A drag fills the areas like the one it started in: crossing a
        // line on the way to the next area leaves the line alone.
        let first = (seeds[0][1] * size[0] + seeds[0][0]) as usize;
        let mut mask: Option<Vec<u8>> = None;
        for seed in seeds {
            let index = (seed[1] * size[0] + seed[0]) as usize;
            if mask.as_ref().is_some_and(|mask| mask[index] > 0)
                || !like(&reference, first, index, settings.tolerance)
            {
                continue;
            }
            let area = fill::area(&reference, size, seed, &settings);
            match mask.as_mut() {
                None => mask = Some(area),
                Some(mask) => {
                    for (into, value) in mask.iter_mut().zip(area) {
                        *into = (*into).max(value);
                    }
                }
            }
        }
        let mut mask = mask?;
        if clip {
            // Auto Select includes the overlap. A bucket may paint under
            // a hairline, but on or above its layer that would hide it.
            if sub.tool == crate::tools::Tool::Fill && settings.follows_ink() {
                let target = self.area_target(arena).ok()?;
                let (under_ink, editing_included) = self.ink_position(sub, target.id, arena)?;
                let protect = if !under_ink || target.mask {
                    Some(std::borrow::Cow::Borrowed(reference.as_slice()))
                } else if editing_included {
                    Some(placed(arena, target.id, target.offset, size)?)
                } else {
                    None
                };
                if let Some(pixels) = protect {
                    for (i, value) in mask.iter_mut().enumerate() {
                        if *value != 0 && !like(&pixels, first, i, settings.tolerance) {
                            *value = 0;
                        }
                    }
                }
            }
            self.clip_area(&mut mask, size);
        }
        Some(mask)
    }

    /// Is there a reference above the color, and does the editing layer
    /// itself contribute to the reference?
    fn ink_position(&self, sub: &SubTool, id: EntityId, arena: &Arena) -> Option<(bool, bool)> {
        if sub.referred() == fill::Refer::Editing {
            return Some((false, true));
        }
        let layers = fill::ReferLayer::of_picture(arena, self.picture()?);
        let refs = fill::referred(
            &layers,
            Some(id),
            &self.doc()?.picked,
            sub.referred(),
            sub.exclude,
        );
        let under_ink = layers
            .iter()
            .rev()
            .take_while(|layer| layer.id != id)
            .any(|layer| refs.contains(&layer.id));
        Some((under_ink, refs.contains(&id)))
    }

    /// A selection limits the result. Its edge never becomes an ink
    /// line or opens an otherwise closed area.
    fn clip_area(&self, mask: &mut [u8], size: [u32; 2]) {
        if let Some(selection) = self.doc().and_then(|doc| doc.selection.as_ref()) {
            for (index, value) in mask.iter_mut().enumerate() {
                let (x, y) = (index as u32 % size[0], index as u32 / size[0]);
                *value = (f32::from(*value) * selection.at(x, y)).round() as u8;
            }
        }
    }

    /// Lays `target`'s color (or clears) at an opacity, mixed by a
    /// blending mode, over the picture pixels `mask` covers, as one undo
    /// step named `label`.
    fn lay_area(
        &mut self,
        target: AreaTarget,
        mask: &[u8],
        size: [u32; 2],
        (opacity, blend): (f32, sue_model::BlendMode),
        label: &str,
        cx: &mut AppletContext<'_>,
    ) {
        let AreaTarget {
            id,
            offset,
            color,
            alpha_lock,
            mask: on_mask,
        } = target;
        match doc::rewrite(
            &cx.world.arena,
            id,
            label,
            |pixels, width, height| match color {
                Some(rgb) if blend != sue_model::BlendMode::Normal => fill::paint_blended(
                    pixels,
                    [width, height],
                    offset,
                    mask,
                    size,
                    Some(rgb),
                    opacity,
                    blend,
                    alpha_lock,
                ),
                Some(rgb) => fill::paint_mask(
                    pixels,
                    [width, height],
                    offset,
                    mask,
                    size,
                    rgb,
                    opacity,
                    alpha_lock,
                ),
                None => fill::paint_blended(
                    pixels,
                    [width, height],
                    offset,
                    mask,
                    size,
                    None,
                    opacity,
                    sue_model::BlendMode::Normal,
                    alpha_lock,
                ),
            },
        ) {
            Ok(Some(edit)) => {
                if Self::apply(cx, edit) && color.is_some() && !on_mask {
                    self.recent.push(self.drawing_color());
                }
            }
            Ok(None) => {}
            Err(error) => cx.fail(error),
        }
    }

    /// A brush that fills holes needs the same protections as Fill leftover.
    pub(in crate::canvas) fn bucket_target(
        &self,
        arena: &Arena,
        sub: &SubTool,
    ) -> Result<AreaTarget, String> {
        if sub.leftover_pen() {
            self.cleanup_target(arena, sub)
        } else {
            self.area_target(arena)
        }
    }

    /// The paint bucket: the areas a click (or a drag, every area it
    /// crosses) at `seeds` reaches fill, as one undo step.
    pub(super) fn bucket(
        &mut self,
        seeds: &[[f32; 2]],
        sub: &SubTool,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let target = match self.bucket_target(&cx.world.arena, sub) {
            Ok(target) => target,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let paint = (sub.tip.opacity, sue_model::BlendMode::Normal);
        if sub.leftover_pen() {
            if sub.tip.opacity <= 0.0 {
                return;
            }
            let Some(mut mask) = self.enclosed_mask(sub, &target, seeds, size, &cx.world.arena)
            else {
                return;
            };
            self.clip_area(&mut mask, size);
            if mask.iter().any(|value| *value > 0) {
                self.lay_area(target, &mask, size, paint, &crate::localize(&sub.name), cx);
            }
            return;
        }
        let Some(mask) = self.flood_mask(seeds, sub, size, &cx.world.arena, true) else {
            return;
        };
        self.lay_area(target, &mask, size, paint, &tr!("fill"), cx);
    }

    /// Both tools find areas in the chosen references, then consult the
    /// editing pixels after growth and antialiasing. A one-pixel overlap
    /// can go under ink on another layer, but must never paint over the
    /// same layer's lines.
    fn enclosed_mask(
        &self,
        sub: &SubTool,
        target: &AreaTarget,
        points: &[[f32; 2]],
        size: [u32; 2],
        arena: &Arena,
    ) -> Option<Vec<u8>> {
        let reference = self.fill_reference(sub, size, arena)?;
        let pen = sub.leftover_pen();
        let mut mask = if pen {
            fill::leftover_pen(&reference, size, points, sub.tip.size, &sub.area())
        } else {
            let mut shape = Selection::new(size[0], size[1]);
            shape.polygon(points, Op::Replace);
            fill::enclosed_with(&reference, size, shape.mask(), &sub.area())
        };
        let recolor = !pen && sub.close_target != fill::Target::All;
        let mut protect = sub.referred() == fill::Refer::Editing;
        if !recolor && !protect && !target.mask {
            let (under_ink, editing_included) = self.ink_position(sub, target.id, arena)?;
            if under_ink {
                protect = editing_included;
            } else {
                // The color layer sits above the ink. A one-pixel
                // overlap here would hide a thin outline completely.
                for (value, pixel) in mask.iter_mut().zip(reference.as_chunks::<4>().0) {
                    if pixel[3] != 0 {
                        *value = 0;
                    }
                }
            }
        }
        drop(reference);
        // A stroke can cross existing color on a layer left out of the
        // references. Leftover pen must still leave that paint alone.
        protect |= pen;
        if protect || recolor {
            let editing = placed(arena, target.id, target.offset, size)?;
            for (value, pixel) in mask.iter_mut().zip(editing.as_chunks::<4>().0) {
                if *value > 0
                    && ((protect && pixel[3] != 0)
                        || (recolor && !sub.close_target.matches(*pixel, sub.tolerance)))
                {
                    *value = 0;
                }
            }
        }
        Some(mask)
    }

    /// Lasso fill and Close and fill: the area drawn round (or, closing,
    /// the areas inside it that lines close off) filled with the drawing
    /// color, within the selection.
    pub(super) fn lasso_fill(
        &mut self,
        sub: &SubTool,
        close: bool,
        points: &[[f32; 2]],
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        if points.len() < 3 {
            return;
        }
        let Ok(target) = self.area_target(&cx.world.arena) else {
            return;
        };
        let mut mask = if !close {
            let mut shape = Selection::new(size[0], size[1]);
            shape.polygon(points, Op::Replace);
            shape.mask().to_vec()
        } else {
            let Some(mask) = self.enclosed_mask(sub, &target, points, size, &cx.world.arena) else {
                return;
            };
            mask
        };
        self.clip_area(&mut mask, size);
        if mask.iter().all(|value| *value == 0) {
            return;
        }
        let label = crate::localize(&sub.name);
        // Lasso fill mixes with what is under it as its Blending mode
        // says.
        let blend = if sub.tool == crate::tools::Tool::Figure {
            sub.blend
        } else {
            sue_model::BlendMode::Normal
        };
        self.lay_area(target, &mask, size, (sub.tip.opacity, blend), &label, cx);
    }

    /// The auto select tool: a flood fill that makes a selection.
    pub(super) fn auto_select(
        &mut self,
        p: Pos2,
        sub: &SubTool,
        op: Op,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        let Some(mask) = self.flood_mask(&[[p.x, p.y]], sub, size, &cx.world.arena, false) else {
            return;
        };
        if let Some(doc) = self.doc_mut() {
            doc.combine_selection(mask, size, op);
        }
    }
}

#[cfg(test)]
pub(in crate::canvas) mod tests {
    //! The canvas side of settings whose controls live in Tool Property
    //! (P4-2): each test sets the sub tool as its control does and runs
    //! the tool's own canvas code.

    use super::*;
    use crate::tools::Tool;
    use sue_core::{PixelFormat, RasterTile2D};

    pub(in crate::canvas) const SIZE: [u32; 2] = [80, 40];

    /// Sue Paint with a picture of 80 by 40 whose layers, bottom first,
    /// hold `layers` (pixels, and whether it is a draft layer), the top
    /// one picked.
    pub(crate) fn with_layers(
        layers: Vec<(Vec<u8>, bool)>,
        work: impl FnOnce(&mut SuePaint, &mut AppletContext<'_>, Vec<EntityId>),
    ) {
        let mut rice =
            sue_rice::RiceSchema::parse(sue_rice::DEFAULT_RICE).expect("the shipped settings");
        sue_wm::register_rice(&mut rice).expect("the shell's settings register");
        let theme = sue_wm::Theme::from_rice(&rice);
        let mut world = sue_wm::World {
            arena: Arena::new(),
            rice,
        };
        let mut history = sue_core::UndoStack::new();
        let mut typing = sue_wm::Typing::default();
        let mut requests = Vec::new();
        let catalog = sue_wm::Catalog::default();
        let mut textures = sue_platform::NoTextures;
        let mut transport = sue_wm::Transport::default();
        let work_list = sue_wm::WorkList::default();
        let mut transfers = sue_wm::Transfers::default();
        let mut cx = AppletContext {
            world: &mut world,
            history: &mut history,
            sue_history: None,
            typing: &mut typing,
            requests: &mut requests,
            catalog: &catalog,
            theme: &theme,
            textures: &mut textures,
            audio: None,
            transport: &mut transport,
            work: &work_list,
            transfers: &mut transfers,
            view: sue_wm::ShellView {
                form_factor: sue_platform::FormFactor::Desktop,
                profile: sue_rice::HardwareProfile::Balanced,
                now: sue_core::clock::Instant::now(),
                dt: 0.0,
                page: None,
                reveal: 1.0,
                interactive: false,
            },
        };
        let (edit, picture) = doc::create(&doc::NewPicture {
            name: "Fill".to_owned(),
            width: SIZE[0],
            height: SIZE[1],
            ..doc::NewPicture::default()
        })
        .expect("a picture");
        assert!(SuePaint::apply(&mut cx, edit));
        let mut ids = Vec::new();
        let mut below = doc::layers(&cx.world.arena, picture)
            .last()
            .map(|info| info.id);
        for (index, (pixels, draft)) in layers.into_iter().enumerate() {
            let raster =
                RasterTile2D::from_bytes(SIZE[0], SIZE[1], PixelFormat::Rgba8, pixels).unwrap();
            let (spawn, id) =
                doc::add_layer_pixels(&cx.world.arena, picture, below, format!("{index}"), raster)
                    .unwrap();
            assert!(SuePaint::apply(&mut cx, spawn));
            if draft {
                let mark = sue_core::txn::SetProperty::new(id, sue_model::picture::DRAFT, true);
                assert!(SuePaint::apply(&mut cx, mark));
            }
            below = Some(id);
            ids.push(id);
        }
        let mut paint = SuePaint::default();
        paint.sync_docs(&cx.world.arena);
        if let Some(doc) = paint.doc_mut() {
            doc.layer = ids.last().copied();
        }
        work(&mut paint, &mut cx, ids);
    }

    /// A clear picture of [`SIZE`] with the pixels `ink` says inked black.
    pub(in crate::canvas) fn picture(ink: impl Fn(u32, u32) -> bool) -> Vec<u8> {
        let mut out = vec![0_u8; (SIZE[0] * SIZE[1] * 4) as usize];
        for y in 0..SIZE[1] {
            for x in 0..SIZE[0] {
                if ink(x, y) {
                    out[((y * SIZE[0] + x) * 4 + 3) as usize] = 255;
                }
            }
        }
        out
    }

    pub(in crate::canvas) fn selection(paint: &SuePaint) -> Selection {
        paint
            .doc()
            .and_then(|doc| doc.selection.clone())
            .expect("a selection")
    }

    pub(in crate::canvas) fn sub(tool: Tool, mode: u8) -> SubTool {
        SubTool::new(tool, "test", mode, crate::brush::Tip::default())
    }

    /// The alpha of `layer` at picture pixel `(x, 10)`.
    fn alpha(cx: &AppletContext<'_>, layer: EntityId, x: u32) -> u8 {
        doc::raster(&cx.world.arena, layer)
            .and_then(|raster| {
                raster
                    .bytes()
                    .map(|bytes| bytes[((10 * SIZE[0] + x) * 4 + 3) as usize])
            })
            .unwrap_or_default()
    }

    #[test]
    fn auto_select_and_fill_take_every_like_pixel_when_not_connected_only() {
        // FGV-21, ABV-26, A25V-23: Apply to connected pixels only.
        let wall = picture(|x, _| (36..45).contains(&x));
        with_layers(vec![(wall, false)], |paint, cx, ids| {
            let mut auto = sub(Tool::AutoSelect, 0);
            paint.auto_select(Pos2::new(10.0, 10.0), &auto, Op::Replace, SIZE, cx);
            let joined = selection(paint);
            assert!(joined.at(10, 10) > 0.0 && joined.at(70, 10) == 0.0);
            auto.connected_only = false;
            paint.auto_select(Pos2::new(10.0, 10.0), &auto, Op::Replace, SIZE, cx);
            let every = selection(paint);
            assert!(every.at(70, 10) > 0.0, "the other side is like it");
            assert_eq!(
                every.at(40, 10),
                0.0,
                "the wall is not (the area tucks a pixel under it)"
            );
            // Fill the same way, as one undo step that undoes whole.
            if let Some(doc) = paint.doc_mut() {
                doc.set_selection(None);
            }
            let mut fill = sub(Tool::Fill, 0);
            fill.connected_only = false;
            let before = doc::raster(&cx.world.arena, ids[0])
                .and_then(|raster| raster.bytes().map(<[u8]>::to_vec))
                .unwrap();
            let depth = cx.history.depth();
            paint.bucket(&[[10.0, 10.0]], &fill, SIZE, cx);
            assert_eq!(alpha(cx, ids[0], 10), 255);
            assert_eq!(alpha(cx, ids[0], 70), 255, "both sides filled");
            assert_eq!(cx.history.depth(), depth + 1);
            assert!(cx.history.undo(cx.world).is_ok());
            let undone = doc::raster(&cx.world.arena, ids[0])
                .and_then(|raster| raster.bytes().map(<[u8]>::to_vec))
                .unwrap();
            assert_eq!(undone, before);
        });
    }

    #[test]
    fn a_fill_that_refers_to_every_layer_leaves_out_the_draft_layers() {
        // A25-4, FG-25: Refer multiple with its exclusions.
        let draft_wall = picture(|x, _| x == 40);
        with_layers(
            vec![(draft_wall, true), (picture(|_, _| false), false)],
            |paint, cx, ids| {
                let mut fill = sub(Tool::Fill, 0).referring(fill::Refer::All);
                fill.exclude.drafts = false;
                paint.bucket(&[[10.0, 10.0]], &fill, SIZE, cx);
                assert_eq!(alpha(cx, ids[1], 10), 255);
                assert_eq!(alpha(cx, ids[1], 70), 0, "the draft's line holds the fill");
                assert!(cx.history.undo(cx.world).is_ok());
                fill.exclude.drafts = true;
                paint.bucket(&[[10.0, 10.0]], &fill, SIZE, cx);
                assert_eq!(alpha(cx, ids[1], 70), 255, "left out, it holds nothing");
            },
        );
    }

    /// The pixel of `layer` at picture pixel `(x, 10)`.
    fn pixel(cx: &AppletContext<'_>, layer: EntityId, x: u32) -> [u8; 4] {
        let bytes = doc::raster(&cx.world.arena, layer)
            .and_then(|raster| raster.bytes().map(<[u8]>::to_vec))
            .unwrap();
        let at = ((10 * SIZE[0] + x) * 4) as usize;
        [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]
    }

    #[test]
    fn darkest_pixel_selects_the_hairline_but_only_paints_under_it() {
        let ink = picture(|x, _| x == 23);
        let clear = picture(|_, _| false);
        with_layers(
            vec![(clear.clone(), false), (ink, false), (clear, false)],
            |paint, cx, ids| {
                let mut auto = sub(Tool::AutoSelect, 0).referring(fill::Refer::All);
                auto.spread = 8;
                auto.scaling_mode = fill::ScalingMode::ToDarkestPixel;
                paint.auto_select(Pos2::new(10.0, 10.0), &auto, Op::Replace, SIZE, cx);
                let selected = selection(paint);
                assert_eq!(&selected.mask()[22..=24], &[255, 255, 0]);
                let mut mask = vec![255; 80 * 40];
                mask[10 * 80 + 22] = 128;
                paint
                    .doc_mut()
                    .unwrap()
                    .set_selection(Selection::from_mask(80, 40, mask));
                paint.set_drawing_color([255, 0, 0]);
                let mut bucket = sub(Tool::Fill, 0);
                bucket.spread = auto.spread;
                bucket.scaling_mode = auto.scaling_mode;
                for (index, refer, edge) in [
                    (0, fill::Refer::All, [255, 0, 0, 255]),
                    (1, fill::Refer::Editing, [0, 0, 0, 255]),
                    (2, fill::Refer::All, [0, 0, 0, 0]),
                ] {
                    let color = ids[index];
                    paint.doc_mut().unwrap().layer = Some(color);
                    bucket.set_referred(refer);
                    let depth = cx.history.depth();
                    paint.bucket(&[[10.0, 10.0]], &bucket, SIZE, cx);
                    assert_eq!(cx.history.depth(), depth + 1);
                    assert_eq!(pixel(cx, color, 22), [255, 0, 0, 128]);
                    assert_eq!(pixel(cx, color, 23), edge);
                    assert_eq!(alpha(cx, color, 24), 0);
                    assert_eq!(pixel(cx, ids[1], 23), [0, 0, 0, 255]);
                    cx.history.undo(cx.world).unwrap();
                    assert_eq!(alpha(cx, color, 22), 0);
                    cx.history.redo(cx.world).unwrap();
                    assert_eq!(pixel(cx, color, 23), edge);
                    cx.history.undo(cx.world).unwrap();
                }
            },
        );
    }

    #[test]
    fn leftover_pen_tap_and_sweep_clip_to_selection_and_undo_as_one_stroke() {
        use egui::{Modifiers, Rect, pos2, vec2};
        let mut art = picture(|x, y| !(y == 10 && matches!(x, 8 | 18 | 24 | 37)));
        for p in art.as_chunks_mut::<4>().0 {
            p[..3].copy_from_slice(&[20, 80, 190]);
        }
        with_layers(vec![(art.clone(), false)], |paint, cx, ids| {
            let id = ids[0];
            paint.set_drawing_color([255, 0, 0]);
            paint.toolbox.pick(Tool::Fill);
            let pen = paint.toolbox.current_mut();
            *pen = SubTool::builtin(Tool::Fill, "Paint unpainted area").unwrap();
            assert!(pen.leftover_pen() && pen.connected_only);
            assert_eq!(pen.referred(), fill::Refer::All);
            pen.tip.size = 3.0;
            let view = Rect::from_min_size(Pos2::ZERO, vec2(SIZE[0] as f32, SIZE[1] as f32));
            let depth = cx.history.depth();
            paint.press(pos2(8.5, 10.5), Modifiers::NONE, false, view, SIZE, cx);
            paint.release(view, SIZE, cx);
            assert_eq!(pixel(cx, id, 8), [255, 0, 0, 255]);
            assert_eq!(cx.history.depth(), depth + 1);
            let mut selection = vec![0; SIZE[0] as usize * SIZE[1] as usize];
            let row = 10 * SIZE[0] as usize;
            selection[row + 18] = 128;
            selection[row + 19..=row + 24].fill(255);
            paint
                .doc_mut()
                .unwrap()
                .set_selection(Selection::from_mask(SIZE[0], SIZE[1], selection));
            paint.toolbox.current_mut().tip.opacity = 0.5;
            paint.press(pos2(12.5, 10.5), Modifiers::NONE, false, view, SIZE, cx);
            for x in [42.5, 12.5, 42.5] {
                paint.drag(pos2(x, 10.5), view, SIZE, cx);
            }
            assert_eq!(cx.history.depth(), depth + 1, "only a guide until release");
            paint.release(view, SIZE, cx);
            let mut expected = art.clone();
            for (x, alpha) in [(8, 255), (18, 64), (24, 128)] {
                expected[(row + x) * 4..][..4].copy_from_slice(&[255, 0, 0, alpha]);
            }
            let bytes = |cx: &AppletContext<'_>| {
                doc::raster(&cx.world.arena, id)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .to_vec()
            };
            assert_eq!(
                bytes(cx),
                expected,
                "overlaps count once and unselected gaps keep their RGB"
            );
            assert_eq!(cx.history.depth(), depth + 2);
            cx.history.undo(cx.world).unwrap();
            assert_eq!(pixel(cx, id, 18), [20, 80, 190, 0]);
            assert_eq!(pixel(cx, id, 8), [255, 0, 0, 255]);
            cx.history.undo(cx.world).unwrap();
            assert_eq!(bytes(cx), art);
            cx.history.redo(cx.world).unwrap();
            cx.history.redo(cx.world).unwrap();
            assert_eq!(bytes(cx), expected);
        });
    }

    #[test]
    fn leftover_pen_uses_selected_ink_and_never_recolors_excluded_flats() {
        let ring = picture(|x, y| {
            ((x == 12 || x == 20) && (6..=14).contains(&y))
                || ((y == 6 || y == 14) && (12..=20).contains(&x))
        });
        let flats = picture(|x, y| (x, y) == (15, 10));
        with_layers(vec![(ring, true), (flats, false)], |paint, cx, ids| {
            let mark = sue_core::txn::SetProperty::new(ids[0], doc::REFERENCE, true);
            assert!(SuePaint::apply(cx, mark));
            paint.set_drawing_color([255, 0, 0]);
            let mut pen = SubTool::builtin(Tool::Fill, "Paint unpainted area").unwrap();
            let path = [[8.5, 10.5], [24.5, 10.5]];
            let depth = cx.history.depth();
            pen.set_referred(fill::Refer::Editing);
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(
                cx.history.depth(),
                depth,
                "no closed ink on the editing layer"
            );
            pen.set_referred(fill::Refer::Reference);
            pen.exclude.drafts = true;
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(cx.history.depth(), depth, "draft reference skipped");
            pen.exclude.drafts = false;
            pen.spread = 2;
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(cx.history.depth(), depth + 1);
            assert_eq!(pixel(cx, ids[1], 16), [255, 0, 0, 255]);
            assert_eq!(pixel(cx, ids[1], 15), [0, 0, 0, 255], "existing flat");
            assert_eq!(alpha(cx, ids[1], 12), 0, "do not cover ink below");
            assert_eq!(alpha(cx, ids[1], 11), 0, "no spill");
        });
    }

    #[test]
    fn leftover_pen_respects_mask_editing_and_locked_alpha() {
        use sue_core::txn::SetProperty;
        let art = picture(|x, y| (x, y) != (14, 10));
        with_layers(vec![(art.clone(), false)], |paint, cx, ids| {
            let layer = ids[0];
            let pen = SubTool::builtin(Tool::Fill, "Paint unpainted area")
                .unwrap()
                .referring(fill::Refer::Editing);
            let path = [[9.5, 10.5], [24.5, 10.5]];
            let depth = cx.history.depth();
            paint.transparent = true;
            paint.bucket(&path, &pen, SIZE, cx);
            paint.transparent = false;
            paint.doc_mut().unwrap().mask_edit = true;
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(
                cx.history.depth(),
                depth,
                "missing mask cannot fall through to art"
            );
            paint.doc_mut().unwrap().mask_edit = false;
            assert!(SuePaint::apply(
                cx,
                SetProperty::new(layer, sue_model::picture::ALPHA_LOCKED, true)
            ));
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(
                cx.history.depth(),
                depth + 1,
                "locked alpha prevents all edits"
            );
            let (edit, mask) = doc::new_mask(&cx.world.arena, layer, |x, y| {
                f32::from(u8::from((x, y) != (18, 10)))
            })
            .unwrap();
            assert!(SuePaint::apply(cx, edit));
            paint.doc_mut().unwrap().mask_edit = true;
            let before = doc::raster(&cx.world.arena, mask)
                .unwrap()
                .bytes()
                .unwrap()
                .to_vec();
            paint.bucket(&path, &pen, SIZE, cx);
            assert_eq!(cx.history.depth(), depth + 3);
            assert!(
                doc::raster(&cx.world.arena, mask)
                    .unwrap()
                    .bytes()
                    .unwrap()
                    .iter()
                    .all(|&v| v == 255)
            );
            assert_eq!(
                doc::raster(&cx.world.arena, layer)
                    .unwrap()
                    .bytes()
                    .unwrap(),
                art.as_slice()
            );
            cx.history.undo(cx.world).unwrap();
            assert_eq!(
                doc::raster(&cx.world.arena, mask).unwrap().bytes().unwrap(),
                before.as_slice()
            );
        });
    }

    #[test]
    fn close_and_fill_closes_a_gap_then_clips_to_the_soft_selection_in_one_edit() {
        let ring = picture(|x, y| {
            ((x == 14 || x == 46) && (4..=32).contains(&y))
                || ((y == 4 || y == 32) && (14..=46).contains(&x) && x != 28)
        });
        with_layers(
            vec![(ring, false), (picture(|_, _| false), false)],
            |paint, cx, ids| {
                let mut fill = SubTool::builtin(Tool::Fill, "Close and fill").unwrap();
                assert_eq!(fill.referred(), fill::Refer::All);
                assert!(fill.connected_only);
                let points = [[3.0, 1.0], [56.0, 1.0], [56.0, 38.0], [3.0, 38.0]];
                let depth = cx.history.depth();
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(cx.history.depth(), depth, "the ring is open");
                fill.gap = 1;
                let mut mask = vec![0; (SIZE[0] * SIZE[1]) as usize];
                for row in mask.as_chunks_mut::<{ SIZE[0] as usize }>().0 {
                    row[21..32].fill(255);
                    row[20] = 80;
                }
                paint
                    .doc_mut()
                    .unwrap()
                    .set_selection(Selection::from_mask(SIZE[0], SIZE[1], mask));
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(cx.history.depth(), depth + 1);
                assert_eq!(alpha(cx, ids[1], 18), 0);
                assert_eq!(alpha(cx, ids[1], 20), 80);
                assert_eq!(alpha(cx, ids[1], 24), 255);
                assert_eq!(alpha(cx, ids[1], 33), 0);
                cx.history.undo(cx.world).unwrap();
                assert_eq!(alpha(cx, ids[1], 24), 0);
                cx.history.redo(cx.world).unwrap();
                assert_eq!(alpha(cx, ids[1], 24), 255);
            },
        );
    }

    #[test]
    fn close_and_fill_honors_chosen_references_exclusions_and_target_after_growth() {
        let ring = |x: u32, y: u32| {
            ((x == 14 || x == 46) && (4..=32).contains(&y))
                || ((y == 4 || y == 32) && (14..=46).contains(&x))
        };
        let ink = picture(ring);
        let mut flats = picture(|x, y| (20..32).contains(&x) && (6..24).contains(&y));
        for p in flats.as_chunks_mut::<4>().0 {
            p[2] = 255;
        }
        with_layers(
            vec![(ink.clone(), true), (flats, false)],
            |paint, cx, ids| {
                let mark = sue_core::txn::SetProperty::new(ids[0], doc::REFERENCE, true);
                assert!(SuePaint::apply(cx, mark));
                let mut fill = SubTool::builtin(Tool::Fill, "Close and fill").unwrap();
                fill.close_target = fill::Target::NotTransparent;
                fill.spread = 3;
                fill.area_aa = crate::brush::AntiAlias::Strong;
                let points = [[3.0, 1.0], [56.0, 1.0], [56.0, 38.0], [3.0, 38.0]];
                let depth = cx.history.depth();
                fill.set_referred(fill::Refer::Selected);
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(cx.history.depth(), depth, "ink is not selected");
                fill.set_referred(fill::Refer::Reference);
                fill.exclude.drafts = true;
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(cx.history.depth(), depth, "the draft is excluded");
                fill.exclude.drafts = false;
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(cx.history.depth(), depth + 1);
                assert_ne!(pixel(cx, ids[1], 24), [0, 0, 255, 255]);
                assert_eq!(alpha(cx, ids[1], 19), 0);
                assert_eq!(alpha(cx, ids[1], 32), 0);
                assert_eq!(
                    doc::raster(&cx.world.arena, ids[0])
                        .unwrap()
                        .bytes()
                        .unwrap(),
                    ink.as_slice()
                );
            },
        );
    }

    #[test]
    fn close_and_fill_overlaps_only_when_color_is_below_the_ink() {
        let ring = picture(|x, y| {
            ((x == 14 || x == 46) && (4..=32).contains(&y))
                || ((y == 4 || y == 32) && (14..=46).contains(&x))
        });
        for above in [true, false] {
            let mut layers = vec![(ring.clone(), false), (picture(|_, _| false), false)];
            if !above {
                layers.reverse();
            }
            with_layers(layers, |paint, cx, ids| {
                let color = ids[usize::from(above)];
                paint.doc_mut().unwrap().layer = Some(color);
                let fill = SubTool::builtin(Tool::Fill, "Close and fill").unwrap();
                let points = [[3.0, 1.0], [56.0, 1.0], [56.0, 38.0], [3.0, 38.0]];
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(alpha(cx, color, 24), 255);
                assert_eq!(alpha(cx, color, 14) > 0, !above);
            });
        }
    }

    #[test]
    fn close_and_fill_protects_ink_on_the_editing_layer_with_either_connectivity() {
        let mut ring = picture(|x, y| {
            ((x == 14 || x == 46) && (4..=32).contains(&y))
                || ((y == 4 || y == 32) && (14..=46).contains(&x))
        });
        for p in ring.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] != 0) {
            p[0] = 255;
        }
        with_layers(vec![(ring, false)], |paint, cx, ids| {
            let mut fill = SubTool::builtin(Tool::Fill, "Close and fill").unwrap();
            fill.set_referred(fill::Refer::Editing);
            fill.area_aa = crate::brush::AntiAlias::Weak;
            let points = [[3.0, 1.0], [56.0, 1.0], [56.0, 38.0], [3.0, 38.0]];
            for connected in [true, false] {
                fill.connected_only = connected;
                paint.lasso_fill(&fill, true, &points, SIZE, cx);
                assert_eq!(alpha(cx, ids[0], 24), 255);
                assert_eq!(alpha(cx, ids[0], 8) > 0, !connected);
                assert_eq!(alpha(cx, ids[0], 60), 0);
                assert_eq!(pixel(cx, ids[0], 14), [255, 0, 0, 255]);
                cx.history.undo(cx.world).unwrap();
            }
        });
    }

    #[test]
    fn a_drag_fill_across_a_line_fills_both_sides_and_leaves_the_line() {
        // AB-20: the drag crosses the line to reach the next area; the
        // line itself is not an area the drag means to fill.
        let wall = picture(|x, _| (38..42).contains(&x));
        with_layers(vec![(wall, false)], |paint, cx, ids| {
            paint.main = [255, 0, 0];
            let fill = sub(Tool::Fill, 0);
            let seeds: Vec<[f32; 2]> = (10..=70).map(|x| [x as f32, 10.0]).collect();
            paint.bucket(&seeds, &fill, SIZE, cx);
            assert_eq!(pixel(cx, ids[0], 10), [255, 0, 0, 255]);
            assert_eq!(pixel(cx, ids[0], 70), [255, 0, 0, 255], "both sides");
            assert_eq!(pixel(cx, ids[0], 40), [0, 0, 0, 255], "the line stays");
            // Started on the line, a drag fills the line alone.
            assert!(cx.history.undo(cx.world).is_ok());
            paint.bucket(&[[40.0, 10.0], [60.0, 10.0]], &fill, SIZE, cx);
            assert_eq!(pixel(cx, ids[0], 40), [255, 0, 0, 255]);
            assert_eq!(pixel(cx, ids[0], 60), [0, 0, 0, 0]);
        });
    }

    #[test]
    fn a_clearing_gradient_keeps_a_layer_whose_transparent_pixels_are_locked() {
        // The transparent color clears like the bucket does: not on a
        // layer with Lock Transparent Pixels.
        let full = picture(|_, _| true);
        with_layers(vec![(full, false)], |paint, cx, ids| {
            let lock =
                sue_core::txn::SetProperty::new(ids[0], sue_model::picture::ALPHA_LOCKED, true);
            assert!(SuePaint::apply(cx, lock));
            paint.transparent = true;
            let gradient = sub(Tool::Gradient, 0);
            let depth = cx.history.depth();
            paint.gradient(Pos2::new(0.0, 0.0), Pos2::new(80.0, 0.0), &gradient, cx);
            assert_eq!(cx.history.depth(), depth, "nothing changed");
            assert_eq!(alpha(cx, ids[0], 5), 255);
            // Unlocked, it clears from full at the start to none at the end.
            assert!(cx.history.undo(cx.world).is_ok());
            paint.gradient(Pos2::new(0.0, 0.0), Pos2::new(80.0, 0.0), &gradient, cx);
            assert_eq!(
                cx.history.depth(),
                depth,
                "the gradient took the lock's place"
            );
            assert!(alpha(cx, ids[0], 1) < 10);
            assert!(alpha(cx, ids[0], 78) > 245);
        });
    }
}
