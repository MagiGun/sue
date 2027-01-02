//! Edit's work on pixels: fills, filters, canvas transforms, clearing,
//! selections by color, Quick Mask and puppet warp.

use std::borrow::Cow;

use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Depth, Entity, EntityId, PixelFormat, RasterTile2D, Relation};
use sue_model::picture;
use sue_wm::{AppletContext, ArenaEdit};

use super::later::{Done, takes_long};
use super::{SuePaint, WarpSession};
use crate::canvas::fill::{AreaTarget, bounds_of};
use crate::color;
use crate::composite::{self, RenderOptions};
use crate::dialogs::{ColorizeDialog, Dialog, FilterDialog};
use crate::doc;
use crate::filters::Filter;
use crate::select::{Op, Selection};

impl SuePaint {
    /// Edit, Advanced Fill with its settings: in the selection (or the
    /// whole canvas), looking at the current layer or every shown one.
    pub(crate) fn advanced_fill_now(&mut self, cx: &mut AppletContext<'_>) {
        let Some(selection) = self.selection_or_all(&cx.world.arena) else {
            return;
        };
        let size = selection.size();
        let settings = self.advanced_fill.clone();
        let refer = if settings.refer_all {
            crate::fill::Refer::All
        } else {
            crate::fill::Refer::Editing
        };
        let Some(sight) = self.area_sight(
            refer,
            settings.exclude,
            settings.vector_path,
            false,
            size,
            &cx.world.arena,
        ) else {
            return;
        };
        let color = match settings.color {
            0 => Some(self.main),
            1 => Some(self.sub),
            2 => None,
            _ => Some(settings.rgb),
        }
        .map(|rgb| rgb.map(|value| f32::from(value) / 255.0));
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let target = AreaTarget {
            id: info.id,
            offset: info.style.offset,
            color,
            alpha_lock: info.alpha_locked,
            mask: false,
        };
        let paint = (settings.opacity / 100.0, settings.blend);
        let label = tr!("advanced-fill");
        let long = takes_long(bounds_of(&selection));
        self.later(cx, &label.clone(), long, move |arena, _| {
            let edit = match sight.look(arena) {
                Some(look) => {
                    let area = crate::fill::advanced_area(&look, &selection, &settings.area);
                    target.lay(arena, &area, paint, &label)?
                }
                None => None,
            };
            Ok(Self::kept(edit, label.clone()))
        });
    }

    /// Keeps `edit` as one undo step named `label`, or says that nothing
    /// changed.
    pub(crate) fn kept(edit: Option<doc::Edit>, label: String) -> Done {
        Box::new(move |_, cx| match edit {
            Some(edit) => {
                Self::apply(cx, edit);
            }
            None => cx.notify(tr!("nothing-changed", label = label)),
        })
    }

    /// Starts puppet warp on the current layer.
    pub(crate) fn start_warp(&mut self, cx: &mut AppletContext<'_>) {
        if self.warp.is_some() || self.transform.is_some() {
            return;
        }
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let Some(before) = doc::held(&cx.world.arena, info.id) else {
            return;
        };
        let size = [before.width(), before.height()];
        let selected = self
            .doc()
            .and_then(|doc| doc.selection.as_ref())
            .and_then(|selection| {
                if before.is_deep() {
                    selected_part::<u16>(&before, selection, info.style.offset)
                } else {
                    selected_part::<u8>(&before, selection, info.style.offset)
                }
            });
        if selected
            .as_ref()
            .and_then(RasterTile2D::bytes)
            .is_some_and(|piece| piece.as_chunks::<4>().0.iter().all(|p| p[3] == 0))
        {
            cx.notify(tr!("nothing-to-transform-here"));
            return;
        }
        let Some(picture) = self.picture() else {
            return;
        };
        self.warp = Some(WarpSession {
            picture,
            layer: info.id,
            size,
            before,
            selected,
            pins: Vec::new(),
            shown: Vec::new(),
            offset: info.style.offset,
            shown_settings: None,
            silhouette: None,
            binding: None,
            mesh: Vec::new(),
            bare: None,
            ghost: None,
            label: tr!("puppet-warp-2"),
        });
        cx.notify(tr!("puppet-warp-click-put-pins-drag"));
    }

    /// Shows the layer bent by the pins as they are now.
    pub(crate) fn warp_preview(&mut self, cx: &mut AppletContext<'_>) {
        self.puppet_preview(cx);
    }

    /// Ends puppet warp: keeps the bend as one undo step, or puts the
    /// layer back.
    pub(crate) fn finish_warp(&mut self, cx: &mut AppletContext<'_>, keep: bool) {
        let Some(mut warp) = self.warp.take() else {
            return;
        };
        self.gesture = None;
        let settings = self.transform_prefs.puppet;
        if keep {
            warp.project(&settings);
        }
        if keep && self.finish_extended_warp(cx, &mut warp) {
            return;
        }
        let after = if keep && warp.changed() {
            warp.bent(&settings)
        } else {
            None
        };
        if let Some(raster) = doc::raster_mut(&mut cx.world.arena, warp.layer) {
            *raster = after.as_ref().unwrap_or(&warp.before).clone();
        }
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
        if let Some(after) = after
            && let Some(patch) = crate::depth::patch(&warp.before, &after)
        {
            cx.record(ArenaEdit(sue_core::txn::RasterEdit::new(
                warp.layer,
                warp.label.clone(),
                vec![patch],
            )));
        }
    }

    /// Select Color Gamut: the pixels near the drawing color, of the current
    /// layer or (with `all`) of every layer as shown.
    pub(crate) fn select_gamut(&mut self, cx: &mut AppletContext<'_>, tolerance: f32, all: bool) {
        let Some(picture) = self.picture() else {
            return;
        };
        let color = self.drawing_color();
        let found = if all {
            composite::flatten(&cx.world.arena, picture, RenderOptions::default()).and_then(
                |tile| {
                    Some(Selection::of_color(
                        tile.bytes()?,
                        tile.width(),
                        tile.height(),
                        color,
                        tolerance,
                    ))
                },
            )
        } else {
            self.layer()
                .and_then(|layer| doc::raster(&cx.world.arena, layer))
                .and_then(|raster| {
                    let offset = self
                        .layer_info(&cx.world.arena)
                        .map_or([0, 0], |info| info.style.offset);
                    let found = Selection::of_color(
                        raster.bytes()?,
                        raster.width(),
                        raster.height(),
                        color,
                        tolerance,
                    );
                    Some(found.shifted([-offset[0], -offset[1]]))
                })
        };
        match found.filter(|selection| !selection.is_empty()) {
            Some(selection) => {
                if let Some(doc) = self.doc_mut() {
                    doc.new_selection(Some(selection));
                }
            }
            None => cx.notify(tr!("no-pixels-color-there")),
        }
    }

    /// Quick Mask: the selection becomes a red layer to paint on, and back.
    pub(crate) fn toggle_quick_mask(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        if let Some(layer) = self.doc().and_then(|doc| doc.quick_mask) {
            let selection = doc::raster(&cx.world.arena, layer).map(Selection::from_alpha);
            if Self::apply(
                cx,
                doc::Edit::new(tr!("quick-mask")).then(doc::delete(layer)),
            ) && let Some(doc) = self.doc_mut()
            {
                doc.quick_mask = None;
                doc.set_selection(selection);
                doc.layer = doc::layers(&cx.world.arena, picture)
                    .last()
                    .map(|info| info.id);
            }
            return;
        }
        let Some(size) = cx
            .world
            .arena
            .get_by_id(picture)
            .ok()
            .and_then(picture::size)
        else {
            return;
        };
        let selection = self.doc().and_then(|doc| doc.selection.clone());
        let selection = selection.unwrap_or_else(|| Selection::new(size[0], size[1]));
        let Ok(raster) = selection.painted([230, 40, 40]) else {
            return;
        };
        let top = doc::layers(&cx.world.arena, picture)
            .last()
            .map(|info| info.id);
        match doc::add_layer_pixels(&cx.world.arena, picture, top, tr!("quick-mask"), raster) {
            Ok((spawn, id)) => {
                let edit = doc::Edit::new(tr!("quick-mask"))
                    .then(spawn)
                    .then(SetProperty::new(id, picture::DRAFT, true))
                    .then(SetProperty::new(id, picture::OPACITY, 0.5));
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.quick_mask = Some(id);
                    doc.layer = Some(id);
                    doc.set_selection(None);
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Runs a filter on the current layer at once.
    pub(crate) fn filter_now(&mut self, cx: &mut AppletContext<'_>, filter: Filter) {
        // A tonal correction with other layers picked reaches them all, as
        // one step.
        if filter.to_text().is_some()
            && self.doc().is_some_and(|doc| !doc.picked.is_empty())
            && let Ok(info) = self.paintable(&cx.world.arena)
            && let Some(raster) = doc::held(&cx.world.arena, info.id)
        {
            let dialog = FilterDialog::new(
                filter,
                info.id,
                raster,
                self.doc().and_then(|doc| doc.selection.clone()),
                info.style.offset,
            );
            self.keep_filter(cx, &dialog);
            return;
        }
        let selection = self.doc().and_then(|doc| doc.selection.clone());
        let offset = self
            .layer_info(&cx.world.arena)
            .map_or([0, 0], |info| info.style.offset);
        self.rewrite(cx, &filter.label(), move |pixels, width, height| {
            crate::at_depth!(pixels, pixels => {
                filter.apply(pixels, width, height, selection.as_ref(), offset);
            });
        });
    }

    /// Opens a filter's dialog over the current layer.
    pub(crate) fn filter_dialog(&mut self, cx: &mut AppletContext<'_>, filter: Filter) {
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let Some(raster) = doc::held(&cx.world.arena, info.id) else {
            return;
        };
        self.dialog = Some(Dialog::Filter(
            FilterDialog::new(
                filter,
                info.id,
                raster,
                self.doc().and_then(|doc| doc.selection.clone()),
                info.style.offset,
            )
            .with_colors(self.main, self.sub),
        ));
    }

    /// The current layer's pixels where they lie on the canvas, as a
    /// selection of the picture.
    pub(crate) fn layer_shape(&self, arena: &Arena) -> Option<Selection> {
        let info = self.layer_info(arena)?;
        let size = picture::size(arena.get_by_id(self.picture()?).ok()?)?;
        let raster = doc::raster(arena, info.id)?;
        Some(Selection::from_alpha(raster).placed(info.style.offset, size))
    }

    /// The selection, or everything when nothing is selected.
    pub(crate) fn selection_or_all(&self, arena: &Arena) -> Option<Selection> {
        let doc = self.doc()?;
        doc.selection.clone().or_else(|| {
            let [width, height] = picture::size(arena.get_by_id(doc.picture).ok()?)?;
            Some(Selection::all(width, height))
        })
    }

    /// Mirrors the canvas (and for 180 degrees, turns it): every layer's
    /// pixels, masks and vector lines go with it, as one undo step.
    pub(crate) fn transform_canvas(
        &mut self,
        cx: &mut AppletContext<'_>,
        flip_h: bool,
        flip_v: bool,
        label: &str,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let long = takes_long(super::later::picture_pixels(&cx.world.arena, picture));
        let named = label.to_owned();
        self.later(cx, label, long, move |arena, _| {
            let edit = doc::flip_canvas(arena, picture, flip_h, flip_v, &named)?;
            Ok(Box::new(move |_, cx| {
                if !edit.is_empty() {
                    Self::apply(cx, edit);
                }
            }))
        });
    }

    /// Edit, Outline Selection: a line `width` pixels wide along the
    /// selection's edge, half inside and half outside, in the drawing
    /// color on the current layer.
    pub(crate) fn outline_selection(&mut self, cx: &mut AppletContext<'_>, width: f32) {
        let Some(selection) = self.doc().and_then(|doc| doc.selection.clone()) else {
            return;
        };
        let half = (width / 2.0).max(0.5);
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let target = AreaTarget {
            id: info.id,
            offset: info.style.offset,
            color: Some(color::unit(self.drawing_color())),
            alpha_lock: info.alpha_locked,
            mask: false,
        };
        let label = tr!("outline-selection");
        let long = takes_long(bounds_of(&selection));
        self.later(cx, &label.clone(), long, move |arena, _| {
            let mut line = selection.expanded(half);
            line.apply(&selection.shrunk(half), Op::Subtract);
            let how = (1.0, sue_model::BlendMode::Normal);
            let edit = target.lay(arena, &line, how, &label)?;
            Ok(Self::kept(edit, label.clone()))
        });
    }

    /// Clears the selected pixels (or, `outside`, the unselected ones).
    pub(crate) fn run_clear(&mut self, cx: &mut AppletContext<'_>, outside: bool, label: &str) {
        let Some(mut selection) = self.selection_or_all(&cx.world.arena) else {
            return;
        };
        if outside {
            selection.invert();
        }
        // While the mask is edited, Delete hides on the mask and leaves
        // the layer's pixels alone (CT-2).
        if let Ok(target) = self.area_target(&cx.world.arena)
            && target.mask
        {
            self.clear_on(cx, (target.id, target.offset), selection, label);
            return;
        }
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        self.clear_on(cx, (info.id, info.style.offset), selection, label);
    }

    /// Clears what `selection` covers of `layer`, which starts at `offset`
    /// in the picture.
    fn clear_on(
        &mut self,
        cx: &mut AppletContext<'_>,
        (layer, offset): (EntityId, [i64; 2]),
        selection: Selection,
        label: &str,
    ) {
        let (long, name) = (takes_long(bounds_of(&selection)), label.to_owned());
        self.later(cx, label, long, move |arena, _| {
            let edit = clear_selected(arena, layer, &name, offset, &selection)?;
            Ok(Self::kept(edit, name.clone()))
        });
    }

    /// Edit, Pick Screen Color (and, with `hide`, Hide Windows and Pick
    /// Screen Color): the next click anywhere on any screen, also outside
    /// Sue, sets the drawing color; a right click or Esc cancels. Where
    /// the system lets no program read the screen it says so.
    fn start_screen_pick(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>, hide: bool) {
        if self.screen_pick.is_some() {
            return;
        }
        let title = if hide {
            tr!("hide-windows-and-pick-screen-color")
        } else {
            tr!("pick-screen-color")
        };
        let wake = ctx.clone();
        match sue_platform::screen::ScreenPick::start(
            hide,
            title,
            Box::new(move || wake.request_repaint()),
        ) {
            Ok(pick) => {
                self.screen_pick = Some(pick);
                cx.notify(tr!("pick-screen-color-hint"));
            }
            Err(_) => cx.notify(tr!("pick-screen-color-unavailable")),
        }
    }

    /// Follows a screen pick under way, once a frame: the picked color
    /// becomes the drawing color, as the Eyedropper sets it.
    pub(crate) fn screen_pick_frame(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        use sue_platform::screen::PickState;
        if let Some(hide) = self.screen_pick_asked.take() {
            self.start_screen_pick(ctx, cx, hide);
        }
        let Some(pick) = self.screen_pick.as_ref() else {
            return;
        };
        match pick.state() {
            PickState::Waiting(_) => {
                // The picker wakes the frame on each change; this is the
                // net under it.
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            }
            PickState::Picked(rgb) => {
                self.screen_pick = None;
                self.set_drawing_color(rgb);
                ctx.request_repaint();
            }
            PickState::Cancelled => self.screen_pick = None,
            PickState::Failed(_) => {
                self.screen_pick = None;
                cx.notify(tr!("pick-screen-color-failed"));
            }
        }
    }

    /// Edit, Colorize: opens its dialog with the current layer as the hint
    /// layer and, as the line art, the layer right above it (else the
    /// topmost other one).
    pub(crate) fn open_colorize(&mut self, cx: &mut AppletContext<'_>) {
        let info = match self.paintable(&cx.world.arena) {
            Ok(info) => info,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let Some(picture) = self.picture() else {
            return;
        };
        let layers = doc::layers(&cx.world.arena, picture);
        let choices: Vec<(EntityId, String)> = layers
            .iter()
            .filter(|layer| {
                layer.id != info.id
                    && doc::raster(&cx.world.arena, layer.id)
                        .is_some_and(|raster| raster.format() == PixelFormat::Rgba8)
            })
            .rev()
            .map(|layer| (layer.id, layer.name.clone()))
            .collect();
        if choices.is_empty() {
            cx.notify(tr!("colorize-needs-line-art"));
            return;
        }
        let above = layers
            .iter()
            .position(|layer| layer.id == info.id)
            .and_then(|at| layers.get(at + 1))
            .and_then(|layer| choices.iter().position(|(id, _)| *id == layer.id))
            .unwrap_or(0);
        self.dialog = Some(Dialog::Colorize(ColorizeDialog {
            hints: info.id,
            choices,
            lines: above,
            blur: 1.0,
            isolated: false,
        }));
    }

    /// OK on Colorize: a new layer of flat colors right under the line
    /// art, as one undo step.
    pub(crate) fn colorize_ok(&mut self, cx: &mut AppletContext<'_>, dialog: &ColorizeDialog) {
        let Some(picture) = self.picture() else {
            return;
        };
        match colorize_edit(&cx.world.arena, picture, dialog) {
            Ok((edit, id)) => {
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.layer = Some(id);
                }
            }
            Err(reason) => cx.notify(reason),
        }
    }
}

/// Borrow ordinary full-canvas layers. Copy only when placing an offset
/// raster or applying a mask for isolated flats.
fn colorize_input<'a>(
    arena: &'a Arena,
    info: &doc::LayerInfo,
    [width, height]: [u32; 2],
    isolated: bool,
) -> Option<Cow<'a, [u8]>> {
    let raster = doc::raster(arena, info.id)?;
    if raster.format() != PixelFormat::Rgba8 {
        return None;
    }
    let bytes = raster.bytes()?;
    let [dx, dy] = info.style.offset;
    let mut input = if [dx, dy] == [0, 0] && [raster.width(), raster.height()] == [width, height] {
        Cow::Borrowed(bytes)
    } else {
        let stride = (width as usize).checked_mul(4)?;
        let mut out = vec![0; stride.checked_mul(height as usize)?];
        let start = dx.clamp(0, i64::from(width));
        let end = dx
            .saturating_add(i64::from(raster.width()))
            .clamp(0, i64::from(width));
        if start < end {
            let from = (start - dx) as usize * 4;
            let len = (end - start) as usize * 4;
            for (y, row) in bytes.chunks_exact(raster.width() as usize * 4).enumerate() {
                let py = dy.saturating_add(y as i64);
                if (0..i64::from(height)).contains(&py) {
                    let to = py as usize * stride + start as usize * 4;
                    out[to..to + len].copy_from_slice(&row[from..from + len]);
                }
            }
        }
        Cow::Owned(out)
    };
    if isolated
        && doc::mask_on(arena, info.id)
        && let Some(mask) = doc::mask_of(arena, info.id).and_then(|id| doc::raster(arena, id))
        && let Some([mx, my]) = doc::mask_offset(arena, info.id)
    {
        for (i, pixel) in input.to_mut().as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if pixel[3] != 0 {
                let x = (i % width as usize) as i64;
                let y = (i / width as usize) as i64;
                let cover = doc::cover(mask, x.saturating_sub(mx), y.saturating_sub(my));
                pixel[3] = (f32::from(pixel[3]) * cover).round() as u8;
            }
        }
    }
    Some(input)
}

fn colorize_edit(
    arena: &Arena,
    picture: EntityId,
    dialog: &ColorizeDialog,
) -> Result<(doc::Edit, EntityId), String> {
    let missing = || tr!("colorize-needs-line-art");
    let size = arena
        .get_by_id(picture)
        .ok()
        .and_then(picture::size)
        .ok_or_else(missing)?;
    let [width, height] = size;
    let layers = doc::layers(arena, picture);
    let lines = layers
        .iter()
        .find(|layer| Some(layer.id) == dialog.line_layer() && layer.id != dialog.hints)
        .ok_or_else(missing)?;
    let hints = layers
        .iter()
        .find(|layer| layer.id == dialog.hints)
        .ok_or_else(missing)?;
    if dialog.isolated {
        // An extra child of an animation track would be an unexposed cel.
        if crate::anim::cel_folder(arena, lines.id).is_some() {
            return Err(tr!("colorize-needs-folder-cel"));
        }
        if lines.style.clip || hints.style.clip {
            return Err(tr!("colorize-needs-unclipped"));
        }
        if !hints.style.visible || hints.style.opacity == 0.0 {
            return Err(tr!("colorize-needs-enclosure"));
        }
    }
    let ink = colorize_input(arena, lines, size, dialog.isolated).ok_or_else(missing)?;
    let marks = colorize_input(arena, hints, size, dialog.isolated).ok_or_else(missing)?;
    let colors = if dialog.isolated {
        crate::colorize::isolated_flats(&ink, &marks, width, height)
            .ok_or_else(|| tr!("colorize-needs-enclosure"))?
    } else {
        crate::colorize::colorize(&ink, &marks, width, height, dialog.blur)
            .ok_or_else(|| tr!("colorize-needs-hints"))?
    };
    let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, colors)
        .map_err(|error| error.to_string())?;
    let mut layer = Entity::new(tr!("colorize"), raster).with_class(sue_model::class::LAYER);
    if dialog.isolated {
        layer = layer.with_property(picture::OPACITY, f64::from(hints.style.opacity));
    }
    // Asking to insert above the previous layer puts the result on top
    // when the ink is bottommost, or in another folder at a boundary.
    let id = layer.id();
    let order = doc::key_below(arena, picture, lines.id);
    let mut spawn =
        SpawnEntity::new(layer).with_relation(Relation::new(picture, CHILD, id).ordered(order));
    if let Some(folder) = doc::folder_of(arena, lines.id) {
        spawn = spawn.with_relation(Relation::new(folder, doc::MEMBER, id));
    }
    let mut edit = doc::Edit::new(tr!("colorize")).then(spawn);
    if dialog.isolated {
        // Hide the original strokes to avoid doubling their opacity.
        edit = edit.then(SetProperty::new(hints.id, picture::VISIBLE, false));
    }
    Ok((edit, id))
}

/// Takes away as much of the alpha of each pixel of `layer`, which starts
/// at `offset` in the picture, as `selection` covers it.
fn clear_selected(
    arena: &Arena,
    layer: EntityId,
    label: &str,
    offset: [i64; 2],
    selection: &Selection,
) -> Result<Option<doc::Edit>, String> {
    doc::rewrite_where(arena, layer, label, offset, selection, |pixels, over| {
        crate::at_depth!(pixels, pixels => crate::fill::clear_mask(pixels, over.size, over.mask));
    })
}

/// What of `layer`, which lies at `[ox, oy]` in the picture, `selection`
/// holds.
fn selected_part<S: Depth>(
    layer: &RasterTile2D,
    selection: &Selection,
    [ox, oy]: [i64; 2],
) -> Option<RasterTile2D> {
    let (width, height) = (layer.width(), layer.height());
    let whole = S::read(layer)?;
    let row = width as usize * 4;
    let mut piece = whole.to_vec();
    // Rows several at a time, on every core; the selection gives its rows
    // cell by cell.
    const ROWS: usize = 64;
    sue_core::pixels::in_bands(&mut piece, row * ROWS, |band, pixels| {
        let top = oy + (band * ROWS) as i64;
        let rows = (pixels.len() / row) as i64;
        let cover = selection.part([ox, top, ox + i64::from(width), top + rows]);
        for (pixel, cover) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(cover) {
            if cover != u8::MAX {
                pixel[3] = S::round(pixel[3].level() * (f32::from(cover) / 255.0));
            }
        }
    });
    S::raster(width, height, layer.format(), piece).ok()
}

#[cfg(test)]
mod selected_part_tests {
    use super::*;

    /// The part a soft selection holds of a layer that reaches past the
    /// picture's edges is each pixel's own alpha times its cover.
    #[test]
    fn the_selected_part_is_each_pixel_by_its_cover() {
        let (w, h, at) = (150_u32, 170_u32, [-20_i64, -35]);
        let pixels: Vec<u8> = (0..w * h * 4).map(|i| (i * 7 % 251) as u8).collect();
        let layer = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels.clone()).unwrap();
        let cover = |x: u32, y: u32| ((x * 3 + y * 5) % 256) as u8;
        let picture = [140_u32, 160_u32];
        let covers: Vec<u8> = (0..picture[0] * picture[1])
            .map(|i| cover(i % picture[0], i / picture[0]))
            .collect();
        let selection = Selection::from_mask(picture[0], picture[1], covers).unwrap();
        let part = selected_part::<u8>(&layer, &selection, at).unwrap();
        for (i, pixel) in part.bytes().unwrap().as_chunks::<4>().0.iter().enumerate() {
            let was = &pixels[i * 4..i * 4 + 4];
            let (x, y) = ((i as u32 % w) as i64 + at[0], (i as u32 / w) as i64 + at[1]);
            let inside = x >= 0 && y >= 0 && x < picture[0].into() && y < picture[1].into();
            let cover = if inside { cover(x as u32, y as u32) } else { 0 };
            let alpha = u8::round(was[3].level() * (f32::from(cover) / 255.0));
            assert_eq!(*pixel, [was[0], was[1], was[2], alpha], "at {x}, {y}");
        }
    }
}

#[cfg(test)]
mod colorize_tests {
    use super::*;
    use sue_core::UndoStack;

    const INK: [u8; 4] = [18, 45, 62, 255];
    const HINT: [u8; 4] = [240, 128, 12, 96];

    /// Ink on the bottom layer with a transparent exterior and two
    /// competing marks on the top layer.
    fn drawing() -> (Arena, EntityId, ColorizeDialog) {
        let mut ink = vec![0; 9 * 9 * 4];
        let mut marks = ink.clone();
        for y in 1..=5 {
            for x in 2..=6 {
                if y == 1 || y == 5 || x == 2 || x == 6 {
                    ink.as_chunks_mut::<4>().0[9 * y + x] = INK;
                }
            }
        }
        marks.as_chunks_mut::<4>().0[9 * 5 + 2] = HINT;
        marks.as_chunks_mut::<4>().0[9 * 5 + 3] = [10, 20, 30, 255];
        let tile = |pixels| RasterTile2D::from_bytes(9, 9, PixelFormat::Rgba8, pixels).unwrap();
        let (create, picture) = doc::create_with_layers(
            &doc::NewPicture {
                width: 9,
                height: 9,
                paper: None,
                ..Default::default()
            },
            vec![("Ink".into(), tile(ink)), ("Hints".into(), tile(marks))],
        )
        .unwrap();
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        history.apply(&mut arena, create).unwrap();
        let layers = doc::layers(&arena, picture);
        let ink = layers[0].id;
        let hints = layers[1].id;
        let place = doc::Edit::new("Place")
            .then(SetProperty::new(ink, picture::X, -1_i64))
            .then(SetProperty::new(ink, picture::Y, 1_i64))
            .then(SetProperty::new(hints, picture::X, 1_i64))
            .then(SetProperty::new(hints, picture::Y, -1_i64))
            .then(SetProperty::new(hints, picture::OPACITY, 0.5_f64));
        history.apply(&mut arena, place).unwrap();
        let (mask, _) = doc::new_mask(&arena, hints, |x, _| if x < 4 { 1.0 } else { 0.0 }).unwrap();
        history.apply(&mut arena, mask).unwrap();
        let dialog = ColorizeDialog {
            hints,
            choices: vec![(ink, "Ink".into())],
            lines: 0,
            blur: 20.0,
            isolated: true,
        };
        (arena, picture, dialog)
    }

    fn bytes(arena: &Arena, id: EntityId) -> &[u8] {
        doc::raster(arena, id).unwrap().bytes().unwrap()
    }

    #[test]
    fn isolated_flats_under_bottom_ink_keep_offsets_masks_and_alpha_in_one_undo_step() {
        let (mut arena, picture, dialog) = drawing();
        let ink = dialog.line_layer().unwrap();
        let hints = dialog.hints;
        let original = [ink, hints].map(|id| bytes(&arena, id).to_vec());
        let mut history = UndoStack::new();
        let (edit, flats) = colorize_edit(&arena, picture, &dialog).unwrap();
        history.apply(&mut arena, edit).unwrap();
        let layers = doc::layers(&arena, picture);
        assert_eq!(
            layers.iter().map(|l| l.id).collect::<Vec<_>>(),
            [flats, ink, hints]
        );
        assert!(!layers[0].locked && layers[0].style.visible);
        assert_eq!(layers[0].style.opacity, 0.5);
        assert!(!layers[2].style.visible);
        for (i, pixel) in bytes(&arena, flats).as_chunks::<4>().0.iter().enumerate() {
            let inside = (2..=4).contains(&(i % 9)) && (3..=5).contains(&(i / 9));
            assert_eq!(*pixel, if inside { HINT } else { [0; 4] });
        }
        let render = |arena: &Arena| {
            composite::render(
                arena,
                picture,
                [0, 0, 9, 9],
                RenderOptions {
                    paper: false,
                    drafts: true,
                },
            )
        };
        let result = render(&arena);
        let pixels = result.as_chunks::<4>().0;
        assert_eq!(pixels[9 * 4 + 1], INK);
        assert_eq!(pixels[9 * 4 + 3][3], 48);
        assert_eq!(pixels[9 * 4 + 4][3], 48);
        assert_eq!(pixels[0], [0; 4]);
        assert_eq!(original, [ink, hints].map(|id| bytes(&arena, id).to_vec()));
        history.undo(&mut arena).unwrap();
        assert!(doc::raster(&arena, flats).is_none());
        assert!(doc::layers(&arena, picture)[1].style.visible);
        history.redo(&mut arena).unwrap();
        assert_eq!(render(&arena), result);
    }

    #[test]
    fn isolated_flats_share_the_ink_folder_and_a_masked_gap_prevents_creation() {
        let (mut arena, picture, dialog) = drawing();
        let ink = dialog.line_layer().unwrap();
        let mut history = UndoStack::new();
        let (group, folder) = doc::new_folder(&arena, picture, Some(ink), true);
        history.apply(&mut arena, group).unwrap();
        let (edit, flats) = colorize_edit(&arena, picture, &dialog).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(doc::members(&arena, picture, folder), [flats, ink]);
        history.undo(&mut arena).unwrap();
        let (cut, _) =
            doc::new_mask(&arena, ink, |x, y| if [x, y] == [3, 2] { 0.0 } else { 1.0 }).unwrap();
        history.apply(&mut arena, cut).unwrap();
        assert!(colorize_edit(&arena, picture, &dialog).is_err());
        let hints = doc::layers(&arena, picture)
            .into_iter()
            .find(|l| l.id == dialog.hints)
            .unwrap();
        assert!(hints.style.visible);
    }

    #[test]
    fn isolated_flats_do_not_create_an_unexposed_animation_cel() {
        let (mut arena, picture, mut dialog) = drawing();
        let mut history = UndoStack::new();
        let timeline = crate::anim::new_timeline(&arena, picture, 24, 4);
        history.apply(&mut arena, timeline).unwrap();
        let sequence = crate::anim::timeline(&arena, picture).unwrap();
        let track = crate::anim::track_folder(&sequence.tracks[0]).unwrap();
        let (create, cel) = crate::anim::new_cel(&arena, picture, track, 0).unwrap();
        history.apply(&mut arena, create).unwrap();
        dialog.choices[0].0 = cel;
        assert_eq!(
            colorize_edit(&arena, picture, &dialog).unwrap_err(),
            tr!("colorize-needs-folder-cel")
        );
    }

    #[test]
    fn ordinary_colorize_still_fills_the_exterior_and_keeps_the_hints_visible() {
        let (mut arena, picture, mut dialog) = drawing();
        dialog.isolated = false;
        let (edit, result) = colorize_edit(&arena, picture, &dialog).unwrap();
        UndoStack::new().apply(&mut arena, edit).unwrap();
        let layers = doc::layers(&arena, picture);
        assert_eq!(layers[0].id, result);
        assert_eq!(layers[2].id, dialog.hints);
        assert!(layers[2].style.visible);
        assert!(
            bytes(&arena, result)
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] == 255)
        );
    }
}
