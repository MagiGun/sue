//! A vector transform keeps the unmodified samples throughout the session.
//! Drag a texture, replay the paths when released, and install geometry
//! and its pixel cache together only on Apply.

use super::extend::Frame;
use super::{
    AppletContext, EntityId, Ghost, Pos2, Quad, RasterTile2D, SuePaint, TransformSession, Ui, doc,
};
use crate::vector::transform::{self as paths, Invalid, Mapping};
use crate::vector::{self, Line};
use sue_core::txn::{RasterEdit, ReplaceComponent, SetExtension, SetProperty};
use sue_core::{Arena, PixelFormat};
use sue_model::{Geometry, picture};

#[derive(Clone, Debug)]
pub(super) struct Editing {
    layer: EntityId,
    revision: u64,
    offset: [i64; 2],
    local: [f32; 4],
    lines: Vec<Line>,
    picked: Vec<usize>,
    pub(super) by_selection: bool,
    pub(super) thicken: bool,
    original: RasterTile2D,
    // These are shared handles. A separate lifted image is needed only
    // when dragging a subset of the layer's lines.
    lifted: Option<RasterTile2D>,
    preview: Option<RasterTile2D>,
    shown: Option<(Quad, bool, bool)>,
}

impl Editing {
    pub(super) fn begin(
        paint: &SuePaint,
        arena: &Arena,
        info: &doc::LayerInfo,
    ) -> Result<Self, String> {
        let layer = info.id;
        let offset = info.style.offset;
        if paint.doc().is_some_and(|doc| doc.mask_edit) && doc::mask_of(arena, layer).is_some() {
            return Err(tr!("transform-vector-mask"));
        }
        let original = doc::held(arena, layer).ok_or_else(|| tr!("nothing-to-transform-here"))?;
        let lines = vector::layer_lines(arena, layer);
        if lines.is_empty() {
            return Err(tr!("nothing-to-transform-here"));
        }
        if !vector::can_replay(&lines) {
            return Err(tr!("lines-cannot-replay"));
        }
        let mut by_selection = false;
        let mut picked = if let Some(picks) = paint.picked_on(layer) {
            picks
        } else if let Some(selection) = paint.doc().and_then(|doc| doc.selection.as_ref()) {
            by_selection = true;
            crate::commands::overlapping_lines(selection, &lines, offset)
        } else {
            (0..lines.len()).collect()
        };
        picked.retain(|&index| index < lines.len());
        picked.sort_unstable();
        picked.dedup();
        if picked.is_empty() {
            return Err(tr!("no-vector-line-in-the-selected-area"));
        }
        let local = paths::ink_bounds(&lines, &picked).ok_or_else(|| tr!("transform-limit"))?;
        let revision = arena
            .get_by_id(layer)
            .map_err(|_| tr!("nothing-to-transform-here"))?
            .revision();
        Ok(Self {
            layer,
            revision,
            offset,
            local,
            lines,
            picked,
            by_selection,
            thicken: paint.line_thicken,
            original,
            lifted: None,
            preview: None,
            shown: None,
        })
    }

    pub(super) fn rect(&self) -> [f32; 4] {
        let [x, y, r, b] = self.local;
        let [dx, dy] = self.offset.map(|v| v as f32);
        [x + dx, y + dy, r + dx, b + dy]
    }

    fn local_quad(&self, quad: Quad) -> Quad {
        let [dx, dy] = self.offset.map(|v| v as f32);
        quad.map(|[x, y]| [x - dx, y - dy])
    }

    fn unchanged(&self, quad: Quad) -> bool {
        let original = vector::corners(self.rect());
        quad.iter()
            .flatten()
            .zip(original.iter().flatten())
            .all(|(a, b)| (a - b).abs() <= (b.abs() * 2. * f32::EPSILON).max(0.0001))
    }

    fn size(&self) -> [u32; 2] {
        [self.original.width(), self.original.height()]
    }

    fn current(&self, arena: &Arena) -> bool {
        arena
            .get_by_id(self.layer)
            .is_ok_and(|layer| layer.revision() == self.revision)
    }

    fn transformed(&self, quad: Quad, keep: bool) -> Result<Vec<Line>, String> {
        let local = self.local_quad(quad);
        Frame::around(self.size(), local).map_err(|()| tr!("transform-limit"))?;
        let projection = Mapping::new(self.local, local, self.thicken)
            .ok_or_else(|| tr!("transform-vector-box"))?;
        projection
            .project(&self.lines, &self.picked, keep)
            .map_err(|error| match error {
                Invalid::Box => tr!("transform-vector-box"),
                Invalid::Symmetry => tr!("transform-vector-symmetry"),
            })
    }

    /// A clear layer of `size`, as deep as the original.
    fn blank(&self, [w, h]: [u32; 2]) -> Option<RasterTile2D> {
        let mut raster = RasterTile2D::new(w, h, PixelFormat::Rgba8).ok()?;
        raster.set_deep(self.original.is_deep());
        Some(raster)
    }

    /// `lines` painted onto a clear layer of `size`.
    fn painted(&self, lines: &[Line], size: [u32; 2]) -> Option<RasterTile2D> {
        vector::render_like(lines, &self.blank(size)?)
    }

    /// Replay one half of a line selection on a clear canvas. Subtraction
    /// from the cached pixels cannot reveal ink under a crossing stroke.
    fn half(&self, selected: bool) -> Option<RasterTile2D> {
        if selected && self.picked.len() == self.lines.len() {
            return Some(self.original.clone());
        }
        let mut raster = self.blank(self.size())?;
        for (i, line) in self.lines.iter().enumerate() {
            if self.picked.binary_search(&i).is_ok() == selected {
                line.paint(&mut raster);
            }
        }
        Some(raster)
    }

    fn show(&mut self, arena: &mut Arena, image: RasterTile2D) -> bool {
        if !self.current(arena) {
            return false;
        }
        let Some(raster) = doc::raster_mut(arena, self.layer) else {
            return false;
        };
        *raster = image.clone();
        self.preview = Some(image);
        if let Ok(layer) = arena.get_by_id(self.layer) {
            self.revision = layer.revision();
        }
        true
    }

    fn restore(&self, arena: &mut Arena) {
        if let Some(shown) = &self.preview
            && let Some(raster) = doc::raster(arena, self.layer)
            && raster.shares_pixels_with(shown)
            && !raster.shares_pixels_with(&self.original)
            && let Some(raster) = doc::raster_mut(arena, self.layer)
        {
            *raster = self.original.clone();
        }
    }

    /// The cache may grow past any edge. Its change of origin must not
    /// displace other lines, symmetry axes or a linked layer mask.
    fn edit(&self, arena: &Arena, quad: Quad, keep: bool) -> Result<doc::Edit, String> {
        let label = tr!("transform-lines");
        let mut lines = self.transformed(quad, keep)?;
        let appended;
        let target = if keep {
            appended = (self.lines.len()..lines.len()).collect::<Vec<_>>();
            &appended
        } else {
            &self.picked
        };
        let rect = paths::ink_bounds(&lines, target).ok_or_else(|| tr!("transform-limit"))?;
        let frame = Frame::around(self.size(), vector::corners(rect))
            .map_err(|()| tr!("transform-limit"))?;
        paths::rebase(&mut lines, frame.origin);
        let original = arena
            .get_by_id(self.layer)
            .ok()
            .and_then(|layer| layer.ext::<Geometry>())
            .ok_or_else(|| tr!("lines-cannot-replay"))?;
        let geometry = paths::geometry(original, &lines, if keep { &self.picked } else { &[] })
            .ok_or_else(|| tr!("lines-cannot-replay"))?;
        let painted = self
            .preview
            .as_ref()
            .filter(|_| {
                frame == Frame::new(self.size()) && self.shown == Some((quad, keep, self.thicken))
            })
            .cloned()
            .or_else(|| self.painted(&lines, frame.size))
            .ok_or_else(|| tr!("transform-limit"))?;
        let mut edit = doc::Edit::new(&label).then(SetExtension::set(self.layer, geometry));
        if frame == Frame::new(self.size()) {
            if let Some(patch) = crate::depth::patch(&self.original, &painted) {
                edit = edit.then(RasterEdit::new(self.layer, &label, vec![patch]));
            }
        } else {
            edit = edit.then(ReplaceComponent::new(self.layer, painted, &label));
            let linked =
                doc::mask_of(arena, self.layer).filter(|_| doc::mask_linked(arena, self.layer));
            for (axis, key) in [picture::X, picture::Y].iter().enumerate() {
                let by = frame.origin[axis];
                if by == 0 {
                    continue;
                }
                let position = self.offset[axis]
                    .checked_add(by)
                    .ok_or_else(|| tr!("transform-limit"))?;
                edit = edit.then(SetProperty::new(self.layer, *key, position));
                if let Some(mask) = linked
                    && let Ok(entity) = arena.get_by_id(mask)
                {
                    let previous = picture::LayerStyle::of(entity).offset[axis];
                    let next = previous
                        .checked_sub(by)
                        .ok_or_else(|| tr!("transform-limit"))?;
                    edit = edit.then(SetProperty::new(mask, *key, next));
                }
            }
        }
        Ok(edit)
    }
}

impl TransformSession {
    /// While dragging, only put the background into the cached raster.
    /// At rest, replay exactly once for each new box or setting.
    pub(super) fn preview_lines(
        &mut self,
        cx: &mut AppletContext<'_>,
        dragging: bool,
        keep: bool,
    ) -> bool {
        let quad = self.quad();
        let Some(edit) = &mut self.vector else {
            return false;
        };
        let arena = &mut cx.world.arena;
        if !edit.current(arena) {
            return false;
        }
        let original = !keep && edit.unchanged(quad);
        let beyond = !original
            && Frame::around(edit.size(), edit.local_quad(quad)) != Ok(Frame::new(edit.size()));
        if dragging || beyond {
            if self.bare == Some(keep) {
                return false;
            }
            if edit.lifted.is_none() {
                edit.lifted = edit.half(true);
            }
            let Some(background) = (if keep {
                Some(edit.original.clone())
            } else {
                edit.half(false)
            }) else {
                return false;
            };
            if edit.lifted.is_none() || !edit.show(arena, background) {
                return false;
            }
            self.bare = Some(keep);
            edit.shown = None;
            return true;
        }
        let target = Some((quad, keep, edit.thicken));
        if self.bare.is_none() && edit.shown == target {
            return false;
        }
        if original && edit.preview.is_none() {
            edit.shown = target;
            return false;
        }
        let image = if original {
            Some(edit.original.clone())
        } else {
            edit.transformed(quad, keep)
                .ok()
                .and_then(|lines| edit.painted(&lines, edit.size()))
        };
        if let Some(image) = image {
            if !edit.show(arena, image) {
                return false;
            }
        } else {
            // Never allow a failed replay's fallback to become a candidate
            // for the final cache. A later Apply must retry or report why.
            if !edit.show(arena, edit.original.clone()) {
                return false;
            }
            edit.preview = None;
        }
        self.bare = None;
        edit.shown = target;
        true
    }

    pub(super) fn line_ghost(
        &mut self,
        ui: &Ui,
        painter: &egui::Painter,
        screen: &dyn Fn([f32; 2]) -> Pos2,
    ) {
        let quad = self.quad();
        let Some(edit) = &self.vector else { return };
        let Some(pixels) = edit.lifted.as_ref().and_then(RasterTile2D::bytes) else {
            return;
        };
        if Mapping::new(edit.local, edit.local_quad(quad), edit.thicken).is_none() {
            return;
        }
        let steps = if self.free { 12 } else { 1 };
        let mut from = Vec::with_capacity((steps + 1) * (steps + 1));
        let mut to = Vec::with_capacity((steps + 1) * (steps + 1));
        let [x, y, r, b] = edit.local;
        for row in 0..=steps {
            for col in 0..=steps {
                let [u, v] = [col, row].map(|i| i as f32 / steps as f32);
                from.push([x + (r - x) * u, y + (b - y) * v]);
                to.push(crate::transform::on_quad(&quad, [u, v]));
            }
        }
        let faces = crate::warp::lattice_faces([steps + 1; 2], &from, &to);
        let mesh = Ghost::pinned(
            &mut self.ghost,
            ui.ctx(),
            (pixels, edit.size()),
            false,
            screen,
            &faces,
        );
        painter.add(egui::Shape::mesh(mesh));
    }
}

impl SuePaint {
    pub(super) fn finish_lines_transform(
        &mut self,
        cx: &mut AppletContext<'_>,
        session: TransformSession,
        keep: bool,
    ) {
        let quad = session.quad();
        let Some(edit) = session.vector else { return };
        self.line_thicken = edit.thicken;
        let current = edit.current(&cx.world.arena);
        edit.restore(&mut cx.world.arena);
        let copy = self.transform_prefs.keep_original;
        if keep && !current {
            cx.fail(tr!("transform-vector-stale"));
        } else if keep && (copy || !edit.unchanged(quad)) {
            match edit.edit(&cx.world.arena, quad, copy) {
                Ok(step) => {
                    // The transaction owns its delta. Release the preview
                    // and original handles before RasterEdit writes, so
                    // this session alone cannot force a full pixel copy.
                    drop(edit);
                    Self::apply(cx, step);
                }
                Err(why) => cx.fail(why),
            }
        }
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }
}

#[cfg(test)]
mod tests;
