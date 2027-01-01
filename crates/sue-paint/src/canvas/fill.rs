//! Fills and selections by area: the flood mask, the bucket, lasso
//! fill, auto select and gradients.
//!
//! What a fill looks at is what the canvas shows at the frame shown (an
//! animation's other cels stay out of it); where it lays its color is
//! [`AreaTarget`]: the editing layer, or its mask while the mask is being
//! edited, and the transparent color clears instead of painting.

use egui::Pos2;
use sue_brush::pixel::dither::DitherMix;
use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

use crate::color;
use crate::composite::FrameView;
use crate::doc;
use crate::fill::{self, Look};
use crate::select::{Op, Selection};
use crate::studio::SuePaint;
use crate::studio::later::{Done, Stop, pixels, takes_long};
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

/// How a fill lays its color over an area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AreaInk {
    pub(crate) opacity: f32,
    pub(crate) blend: sue_model::BlendMode,
    /// Only on a pattern of its pixels, and the color of those between.
    pub(crate) dither: Option<(DitherMix, Option<[f32; 3]>)>,
}

impl From<(f32, sue_model::BlendMode)> for AreaInk {
    /// All over the area.
    fn from((opacity, blend): (f32, sue_model::BlendMode)) -> Self {
        Self {
            opacity,
            blend,
            dither: None,
        }
    }
}

impl AreaTarget {
    /// The raster written, as a fill looks at it.
    fn look<'a>(&self, arena: &'a Arena, size: [u32; 2]) -> Option<Look<'a>> {
        Look::layer(doc::raster(arena, self.id)?, self.offset, size)
    }

    /// The edit that lays the color (or clears) at an opacity, mixed by a
    /// blending mode, over the picture pixels `shape` covers.
    pub(crate) fn lay(
        &self,
        arena: &Arena,
        shape: &Selection,
        ink: impl Into<AreaInk>,
        label: &str,
    ) -> Result<Option<doc::Edit>, String> {
        let AreaInk {
            opacity,
            blend,
            dither,
        } = ink.into();
        let normal = blend == sue_model::BlendMode::Normal;
        let lock = self.alpha_lock;
        doc::rewrite_where(arena, self.id, label, self.offset, shape, |pixels, over| {
            let doc::Covered { size, mask, .. } = over;
            let at = [0, 0];
            let mut pixels = pixels;
            let mut lay = |color: Option<[f32; 3]>, mask: &[u8]| {
                crate::at_depth!(&mut pixels, pixels => match color {
                    Some(rgb) if normal => {
                        fill::paint_mask(pixels, size, at, mask, size, rgb, opacity, lock);
                    }
                    _ => {
                        let blend = if color.is_some() { blend } else { Default::default() };
                        fill::paint_blended(
                            pixels, size, at, mask, size, color, opacity, blend, lock,
                        );
                    }
                });
            };
            let Some((mix, between)) = dither else {
                return lay(self.color, mask);
            };
            lay(self.color, &mix.part(mask, size[0], over.at, false));
            if between.is_some() && self.color.is_some() && !self.mask {
                lay(between, &mix.part(mask, size[0], over.at, true));
            }
        })
    }
}

/// What a fill or a selection by color looks at, told once, so that a
/// worker can look at it too.
#[derive(Clone, Debug)]
pub(crate) struct Sight {
    picture: EntityId,
    size: [u32; 2],
    refer: fill::Refer,
    exclude: fill::Exclude,
    /// The layer or the mask edited.
    editing: Option<AreaTarget>,
    layer: Option<EntityId>,
    picked: Vec<EntityId>,
    /// Vector layers as their lines' middles.
    paths: bool,
    frame: Option<FrameView>,
}

impl Sight {
    /// Its pixels in the document as it is.
    pub(crate) fn look<'a>(&self, arena: &'a Arena) -> Option<Look<'a>> {
        if self.refer == fill::Refer::Editing {
            return self.editing?.look(arena, self.size);
        }
        if self.paths {
            let pixels = crate::vector::path_reference(
                arena,
                self.picture,
                self.size,
                self.layer,
                &self.picked,
                self.refer,
                self.exclude,
            )?;
            return Look::pixels(pixels, self.size);
        }
        Look::referring(
            arena,
            self.picture,
            self.size,
            self.layer,
            &self.picked,
            self.refer,
            self.exclude,
            self.frame.as_ref(),
        )
    }
}

/// `true` if the colors `a` and `b` are alike within `tolerance` (0 to
/// 1), compared premultiplied as a fill compares.
pub(crate) fn like(a: [u8; 4], b: [u8; 4], tolerance: f32) -> bool {
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    let laid = |pixel: [u8; 4], channel: usize| {
        let alpha = if channel == 3 {
            255
        } else {
            u32::from(pixel[3])
        };
        u32::from(pixel[channel]) * alpha / 255
    };
    (0..4).all(|channel| laid(a, channel).abs_diff(laid(b, channel)) <= limit)
}

/// The area a flood fill from each of `seeds` (picture pixels) reaches
/// together. A seed inside the area already taken adds nothing.
pub(crate) fn flooded(
    look: &Look<'_>,
    seeds: &[[u32; 2]],
    settings: &fill::AreaSettings,
    stop: Stop<'_>,
) -> Option<Selection> {
    // A drag fills the areas like the one it started in: crossing a line
    // on the way to the next area leaves the line alone.
    let first = look.at(*seeds.first()?);
    let mut taken: Option<Selection> = None;
    for seed in seeds {
        let in_it = |area: &Selection| area.value(seed[0], seed[1]) > 0;
        if taken.as_ref().is_some_and(in_it) || !like(first, look.at(*seed), settings.tolerance) {
            continue;
        }
        let area = fill::area(look, *seed, settings, stop)?;
        match &mut taken {
            None => taken = Some(area),
            Some(taken) => taken.apply(&area, Op::Add),
        }
    }
    taken
}

/// The pixels of a picture of `size` that `seeds` lie in.
pub(in crate::canvas) fn seeds_in(seeds: &[[f32; 2]], size: [u32; 2]) -> Vec<[u32; 2]> {
    let inside = |p: &&[f32; 2]| {
        p[0] >= 0.0 && p[1] >= 0.0 && p[0] < size[0] as f32 && p[1] < size[1] as f32
    };
    let places = seeds.iter().filter(inside);
    places.map(|p| [p[0] as u32, p[1] as u32]).collect()
}

/// How many pixels an area looks at.
pub(crate) fn bounds_of(area: &Selection) -> u64 {
    let [x0, y0, x1, y1] = area.bounds().unwrap_or_default();
    pixels([x1 - x0, y1 - y0])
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

    /// What Fill and Auto Select look at: the editing layer (or the mask
    /// being edited) alone, or the layers `sub` refers to as the frame
    /// shown shows them.
    pub(in crate::canvas) fn fill_sight(
        &self,
        sub: &SubTool,
        size: [u32; 2],
        arena: &Arena,
    ) -> Option<Sight> {
        let closing =
            sub.tool == crate::tools::Tool::Fill && sub.mode == crate::tools::CLOSE_AND_FILL;
        let mut exclude = sub.exclude;
        // When recoloring flats, the editing layer supplies the target
        // colors. The chosen ink layers still define the boundaries.
        if closing && sub.close_target != fill::Target::All {
            exclude.editing = true;
        }
        let paths = self.fill_vector_path && sub.tool == crate::tools::Tool::Fill;
        self.area_sight(sub.referred(), exclude, paths, closing, size, arena)
    }

    /// What `refer` names, less what `exclude` leaves out: with `paths`,
    /// vector layers as their lines' middles, and with `frame`, always as
    /// the frame out shows them.
    pub(crate) fn area_sight(
        &self,
        refer: fill::Refer,
        exclude: fill::Exclude,
        paths: bool,
        frame: bool,
        size: [u32; 2],
        arena: &Arena,
    ) -> Option<Sight> {
        let on_layer = |info: doc::LayerInfo| AreaTarget {
            id: info.id,
            offset: info.style.offset,
            color: None,
            alpha_lock: false,
            mask: false,
        };
        let mask = self.area_target(arena).ok().filter(|target| target.mask);
        // Static vector paths omit animation transforms and hidden
        // cels. Keep the displayed frame as the lasso's reference.
        let frame = if frame || !paths {
            self.frame_view(arena)
        } else {
            None
        };
        Some(Sight {
            picture: self.picture()?,
            size,
            refer,
            exclude,
            editing: mask.or_else(|| self.layer_info(arena).map(on_layer)),
            layer: self.layer(),
            picked: self.doc().map(|doc| doc.picked.clone()).unwrap_or_default(),
            paths: paths && frame.is_none(),
            frame,
        })
    }

    /// The selection a fill keeps to. Its edge never becomes an ink line
    /// or opens an otherwise closed area.
    pub(in crate::canvas) fn fill_within(&self) -> Option<Selection> {
        self.doc().and_then(|doc| doc.selection.clone())
    }

    /// Keeps what was filled as one undo step.
    fn laid(target: AreaTarget, edit: Option<doc::Edit>) -> Done {
        Box::new(move |paint, cx| {
            if let Some(edit) = edit
                && Self::apply(cx, edit)
                && target.color.is_some()
                && !target.mask
            {
                paint.recent.push(paint.drawing_color());
            }
        })
    }

    /// How `sub` dithers what it fills, with the color between.
    fn dither_ink(&self, sub: &SubTool) -> Option<(DitherMix, Option<[f32; 3]>)> {
        let other = if self.sub_active { self.main } else { self.sub };
        sub.dither
            .map(|mix| (mix, mix.both.then(|| color::unit(other))))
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
        let target = match self.area_target(&cx.world.arena) {
            Ok(target) => target,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let Some(sight) = self.fill_sight(sub, size, &cx.world.arena) else {
            return;
        };
        let tiled = self.tiled();
        let seeds: Vec<[f32; 2]> = seeds.iter().map(|at| tiled.inside(*at, size)).collect();
        let (seeds, settings) = (seeds_in(&seeds, size), sub.area());
        let paint = AreaInk {
            opacity: sub.tip.opacity,
            blend: sue_model::BlendMode::Normal,
            dither: self.dither_ink(sub),
        };
        let (within, label) = (self.fill_within(), tr!("fill"));
        let long = takes_long(pixels(size));
        self.later(cx, &label.clone(), long, move |arena, stop| {
            let area = (sight.look(arena))
                .and_then(|look| tiled.flooded(&look, &seeds, &settings, stop))
                .map(|area| held(area, within.as_ref()));
            let edit = match area {
                Some(area) => target.lay(arena, &area, paint, &label)?,
                None => None,
            };
            Ok(Self::laid(target, edit))
        });
    }

    /// How Close and fill keeps to what `sub` says it may paint on. It
    /// finds the areas in the chosen references, then consults the
    /// editing pixels after growth and antialiasing. A one-pixel tuck can
    /// go under ink on another layer, but must never paint over the same
    /// layer's lines.
    fn closing(&self, sub: &SubTool, target: &AreaTarget, arena: &Arena) -> Option<Closing> {
        let recolor = sub.close_target != fill::Target::All;
        let mut protect = sub.referred() == fill::Refer::Editing;
        let mut beside_ink = false;
        if !recolor && !protect && !target.mask {
            let layers = fill::ReferLayer::of_picture(arena, self.picture()?);
            let refs = fill::referred(
                &layers,
                Some(target.id),
                &self.doc()?.picked,
                sub.referred(),
                sub.exclude,
            );
            let under_ink = layers
                .iter()
                .rev()
                .take_while(|layer| layer.id != target.id)
                .any(|layer| refs.contains(&layer.id));
            if under_ink {
                protect = refs.contains(&target.id);
            } else {
                // The color layer sits above the ink. A one-pixel
                // overlap here would hide a thin outline completely.
                beside_ink = true;
            }
        }
        Some(Closing {
            settings: sub.area(),
            beside_ink,
            protect,
            recolor: recolor.then_some((sub.close_target, sub.tolerance)),
        })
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
        let arena = &cx.world.arena;
        let Ok(target) = self.area_target(arena) else {
            return;
        };
        let how = if !close {
            Some(Lasso::Whole)
        } else if sub.mode == crate::tools::PAINT_UNPAINTED {
            // Every layer as it shows, but the paper.
            let exclude = fill::Exclude {
                paper: true,
                ..fill::Exclude::default()
            };
            self.area_sight(fill::Refer::All, exclude, false, true, size, arena)
                .map(Lasso::Unpainted)
        } else {
            (self.fill_sight(sub, size, arena))
                .zip(self.closing(sub, &target, arena))
                .map(|(sight, closing)| Lasso::Closed(sight, closing))
        };
        let Some(how) = how else {
            return;
        };
        let shape = self.tiled().together(size, |by| {
            let points: Vec<[f32; 2]> = (points.iter())
                .map(|at| [at[0] + by[0], at[1] + by[1]])
                .collect();
            let mut shape = Selection::new(size[0], size[1]);
            shape.polygon(&points, Op::Replace);
            shape
        });
        let label = crate::localize(&sub.name);
        // Lasso fill mixes with what is under it as its Blending mode
        // says.
        let blend = if sub.tool == crate::tools::Tool::Figure {
            sub.blend
        } else {
            sue_model::BlendMode::Normal
        };
        let paint = AreaInk {
            opacity: sub.tip.opacity,
            blend,
            dither: self.dither_ink(sub),
        };
        let within = self.fill_within();
        let long = takes_long(bounds_of(&shape));
        self.later(cx, &label.clone(), long, move |arena, _| {
            let area = match &how {
                Lasso::Whole => Some(shape.clone()),
                Lasso::Unpainted(sight) => {
                    let open = |pixel: [u8; 4]| pixel[3] < 128;
                    (target.look(arena, size))
                        .zip(sight.look(arena))
                        .map(|(layer, all)| {
                            fill::kept(&fill::kept(&shape, &layer, open), &all, open)
                        })
                }
                Lasso::Closed(sight, closing) => (sight.look(arena))
                    .and_then(|look| closing.area(&look, &target.look(arena, size)?, &shape)),
            };
            let area = area.map(|area| held(area, within.as_ref()));
            let edit = match area.filter(|area| !area.is_empty()) {
                Some(area) => target.lay(arena, &area, paint, &label)?,
                None => None,
            };
            Ok(Self::laid(target, edit))
        });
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
        let Some(sight) = self.fill_sight(sub, size, &cx.world.arena) else {
            return;
        };
        let tiled = self.tiled();
        let (seeds, settings) = (
            seeds_in(&[tiled.inside([p.x, p.y], size)], size),
            sub.area(),
        );
        let picture = sight.picture;
        let long = takes_long(pixels(size));
        self.later(cx, &tr!("auto-select"), long, move |arena, stop| {
            let area =
                (sight.look(arena)).and_then(|look| tiled.flooded(&look, &seeds, &settings, stop));
            Ok(Box::new(move |paint, _| {
                let doc = paint.docs.iter_mut().find(|doc| doc.picture == picture);
                if let (Some(area), Some(doc)) = (area, doc) {
                    let mut selection = doc
                        .selection
                        .clone()
                        .unwrap_or_else(|| Selection::new(size[0], size[1]));
                    selection.apply(&area, op);
                    doc.set_selection(Some(selection));
                }
            }))
        });
    }
}

/// `area` within the selection.
pub(in crate::canvas) fn held(mut area: Selection, within: Option<&Selection>) -> Selection {
    if let Some(within) = within {
        area.hold_to(within);
    }
    area
}

/// What a lasso fills.
enum Lasso {
    Whole,
    /// What nothing was painted on.
    Unpainted(Sight),
    /// What lines close off.
    Closed(Sight, Closing),
}

/// How Close and fill finds its areas, and where it may paint.
struct Closing {
    settings: fill::AreaSettings,
    /// Not on the ink it looks at.
    beside_ink: bool,
    /// Not on what the layer painted has.
    protect: bool,
    /// Only on what of the layer painted is of a kind.
    recolor: Option<(fill::Target, f32)>,
}

impl Closing {
    fn area(&self, look: &Look<'_>, editing: &Look<'_>, lasso: &Selection) -> Option<Selection> {
        let mut area = fill::enclosed_area(look, lasso, &self.settings);
        if self.beside_ink {
            area = fill::kept(&area, look, |pixel| pixel[3] == 0);
        }
        if self.protect || self.recolor.is_some() {
            area = fill::kept(&area, editing, |pixel| {
                let of_kind =
                    |(target, tolerance): (fill::Target, f32)| target.matches(pixel, tolerance);
                !(self.protect && pixel[3] != 0) && self.recolor.is_none_or(of_kind)
            });
        }
        Some(area)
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

    #[test]
    fn advanced_fill_leaves_out_the_kinds_of_layers_it_is_told_to() {
        let draft_wall = picture(|x, _| x == 40);
        with_layers(
            vec![(draft_wall, true), (picture(|_, _| false), false)],
            |paint, cx, ids| {
                paint.advanced_fill.area = fill::AdvancedArea {
                    target: fill::Target::Transparent,
                    anti_alias: false,
                    ..fill::AdvancedArea::default()
                };
                paint.advanced_fill.refer_all = true;
                paint.advanced_fill_now(cx);
                assert_eq!(alpha(cx, ids[1], 10), 255);
                assert_eq!(alpha(cx, ids[1], 40), 0, "the draft's line is not clear");
                assert!(cx.history.undo(cx.world).is_ok());
                paint.advanced_fill.exclude.drafts = true;
                paint.advanced_fill_now(cx);
                assert_eq!(alpha(cx, ids[1], 40), 255, "left out, it is not seen");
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
