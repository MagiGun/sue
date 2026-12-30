//! A scratch editor for the selected action. Only Apply Once touches the
//! drawing. Save a Copy keeps a new, ordinary action in the current set.

mod batch;
pub(super) mod plan;
mod view;

#[cfg(test)]
mod tests;

use std::hash::{DefaultHasher, Hash, Hasher};

use sue_core::txn::RasterEdit;
use sue_core::{Arena, EntityId, PixelFormat};
use sue_wm::AppletContext;

use super::{AutoAction, Step};
use crate::dialogs::Dialog;
use crate::doc;
use crate::select::Selection;
use crate::studio::SuePaint;
use plan::{Plan, Row};

const MAX_STEPS: usize = 128;

/// Playback accepts all registered recordable commands, including
/// parameterized ones and those without a pixel preview.
pub(super) fn blocked_step(steps: &[Step]) -> Option<String> {
    let commands = crate::commands::registry();
    let (index, step) = steps
        .iter()
        .enumerate()
        .find(|(_, step)| !commands.flags(&step.command).has(sue_wm::Flags::RECORDABLE))?;
    Some(tr!(
        "auto-preview-stop",
        number = index + 1,
        command = plan::label(&step.command)
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    picture: EntityId,
    view: u64,
    layer: EntityId,
    revision: u64,
    layer_revision: u64,
    selection: Option<u64>,
    offset: [i64; 2],
}

fn fingerprint(selection: &Selection) -> u64 {
    let mut hash = DefaultHasher::new();
    selection.size().hash(&mut hash);
    selection.mask().hash(&mut hash);
    hash.finish()
}

fn target(paint: &SuePaint, arena: &Arena) -> Result<(Target, String), String> {
    let invalid = || tr!("auto-preview-target");
    let doc = paint.doc().ok_or_else(invalid)?;
    let info = paint.paintable(arena)?;
    batch::writable(arena, info.id)?;
    if !doc.picked.is_empty()
        || doc.mask_edit
        || doc.quick_mask.is_some()
        || !arena
            .get_by_id(info.id)
            .is_ok_and(|entity| entity.class() == sue_model::class::LAYER)
    {
        return Err(invalid());
    }
    Ok((
        Target {
            picture: doc.picture,
            view: doc.gpu_key,
            layer: info.id,
            revision: arena.revision(),
            layer_revision: info.revision,
            selection: doc.selection.as_ref().map(fingerprint),
            offset: info.style.offset,
        },
        info.name,
    ))
}

fn source_pixels(arena: &Arena, layer: EntityId) -> Result<(&[u8], [u32; 2]), String> {
    let invalid = || tr!("auto-preview-target");
    let raster = doc::raster(arena, layer)
        .filter(|r| r.format() == PixelFormat::Rgba8)
        .ok_or_else(invalid)?;
    let size = [raster.width(), raster.height()];
    let bytes = raster.bytes().ok_or_else(invalid)?;
    if size.contains(&0)
        || (size[0] as usize)
            .checked_mul(size[1] as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(bytes.len())
    {
        return Err(invalid());
    }
    Ok((bytes, size))
}

/// Keep only a bounded layer thumbnail and a matching coverage mask. The
/// selection is in canvas coordinates, even for an off-canvas layer.
#[derive(Clone, Debug)]
struct Sample {
    pixels: Vec<u8>,
    size: [u32; 2],
    selection: Option<Selection>,
    scale: f32,
    detail: bool,
}

impl Sample {
    fn capture(
        arena: &Arena,
        source: &Target,
        selection: Option<&Selection>,
    ) -> Result<Self, String> {
        Self::capture_at(arena, source, selection, None)
    }

    fn capture_at(
        arena: &Arena,
        source: &Target,
        selection: Option<&Selection>,
        focus: Option<[f32; 2]>,
    ) -> Result<Self, String> {
        const SIDE: u32 = 192;
        let (before, [w, h]) = source_pixels(arena, source.layer)?;
        let detail = focus.is_some();
        let [left, top] = focus.map_or([0, 0], |point| {
            std::array::from_fn(|i| {
                let extent = [w, h][i];
                ((point[i] * extent as f32).round() as u32)
                    .saturating_sub(SIDE / 2)
                    .min(extent.saturating_sub(SIDE))
            })
        });
        let scale = if detail {
            1.0
        } else {
            (SIDE as f32 / w.max(h) as f32).min(1.0)
        };
        let [width, height] =
            [w, h].map(|side| ((side as f32 * scale).round() as u32).clamp(1, SIDE));
        let count = width as usize * height as usize;
        let mut pixels = Vec::with_capacity(count * 4);
        let mut mask = selection.map(|_| Vec::with_capacity(count));
        let center = |pos: u32, extent: u32, dim: u32| {
            (u64::from(2 * pos + 1) * u64::from(extent) / u64::from(2 * dim)) as u32
        };
        for y in 0..height {
            let sy = if detail {
                top + y
            } else {
                center(y, h, height)
            };
            for x in 0..width {
                let sx = if detail {
                    left + x
                } else {
                    center(x, w, width)
                };
                let start = (sy as usize * w as usize + sx as usize) * 4;
                pixels.extend_from_slice(&before[start..start + 4]);
                if let (Some(sel), Some(mask)) = (selection, mask.as_mut()) {
                    let at = |coord: u32, offset: i64| {
                        u32::try_from(i64::from(coord).saturating_add(offset)).ok()
                    };
                    let coverage = at(sx, source.offset[0])
                        .zip(at(sy, source.offset[1]))
                        .map_or(0.0, |(x, y)| sel.at(x, y));
                    mask.push((coverage * 255.0).round() as u8);
                }
            }
        }
        Ok(Self {
            pixels,
            size: [width, height],
            scale,
            detail,
            selection: mask.and_then(|m| Selection::from_mask(width, height, m)),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Preview {
    name: String,
    scope: String,
    batch: Option<batch::Batch>,
    target: Target,
    rows: Vec<Row>,
    plan: Result<Plan, String>,
    sample: Sample,
    textures: view::Textures,
    add_index: usize,
    saved: Option<String>,
}

impl Preview {
    fn open(paint: &SuePaint, arena: &Arena, action: &AutoAction) -> Result<Self, String> {
        if action.steps.len() > MAX_STEPS {
            return Err(tr!("auto-preview-too-many"));
        }
        let (target, layer) = target(paint, arena)?;
        let selection = paint.doc().and_then(|doc| doc.selection.as_ref());
        let batch = batch::Batch::open(arena, &target, &layer);
        let scope = if selection.is_some() {
            tr!("auto-preview-selection", layer = layer)
        } else {
            tr!("auto-preview-scope", layer = layer)
        };
        let sample = Sample::capture(arena, &target, selection)?;
        let rows: Vec<Row> = action
            .steps
            .iter()
            .enumerate()
            .map(|(i, step)| {
                Row::new(
                    step,
                    action.settings(i),
                    action.step_on(i),
                    action.shows_dialog(i),
                )
            })
            .collect();
        Ok(Self {
            name: action.name.clone(),
            scope,
            batch,
            target,
            plan: Plan::compile(&rows),
            rows,
            sample,
            textures: view::Textures::default(),
            add_index: 0,
            saved: None,
        })
    }

    pub(crate) fn apply_caption(&self) -> Option<String> {
        self.plan.as_ref().ok()?;
        if let Some(book) = self.batch.as_ref().filter(|book| book.enabled) {
            book.validate().ok()?;
            Some(tr!("auto-book-apply", count = book.count()))
        } else {
            Some(tr!("auto-preview-apply"))
        }
    }

    pub(crate) fn can_save(&self) -> bool {
        self.plan.is_ok() && self.saved.is_none()
    }
}

/// Build a single undo transaction before altering any arena state.
/// When duplicating, the patch targets the new ID and undo first restores
/// the copy, then removes it. The original is never patched.
fn make_edit(
    arena: &Arena,
    target: &Target,
    plan: &Plan,
    selection: Option<&Selection>,
    label: &str,
) -> Result<Option<(doc::Edit, EntityId)>, String> {
    let mut edit = doc::Edit::new(label);
    let id = if plan.duplicate {
        let (duplicate, id) = doc::duplicate(arena, target.picture, target.layer)?;
        edit = edit.then(duplicate);
        id
    } else {
        target.layer
    };
    if plan.has_filters() {
        let (_, size) = source_pixels(arena, target.layer)?;
        let invalid = || tr!("auto-preview-target");
        let before = doc::held(arena, target.layer).ok_or_else(invalid)?;
        let mut work = crate::depth::Samples::of(&before).ok_or_else(invalid)?;
        crate::at_depth!(work.pixels(), pixels => {
            plan.apply(pixels, size, selection, target.offset, 1.0);
        });
        let after = work
            .into_raster(size, before.format())
            .map_err(|_| invalid())?;
        if let Some(patch) = crate::depth::patch(&before, &after) {
            edit = edit.then(RasterEdit::new(id, label, vec![patch]));
        }
    }
    Ok((!edit.is_empty()).then_some((edit, id)))
}

impl SuePaint {
    pub(crate) fn auto_preview(&mut self, cx: &mut AppletContext<'_>) {
        let Some(action) = self.auto.sets.get(self.auto.selected).filter(|a| !a.off) else {
            return;
        };
        if self.auto.recording.is_some() || !self.auto.queue.is_empty() || self.dialog.is_some() {
            return;
        }
        match Preview::open(self, &cx.world.arena, action) {
            Ok(preview) => self.dialog = Some(Dialog::AutoPreview(Box::new(preview))),
            Err(reason) => cx.fail(reason),
        }
    }

    pub(crate) fn save_preview_action(
        &mut self,
        cx: &mut AppletContext<'_>,
        preview: &mut Preview,
    ) {
        if !preview.can_save() {
            return;
        }
        let name = tr!("auto-copy-of", name = preview.name.as_str());
        let mut action = match plan::action_copy(&preview.rows, &name) {
            Ok(copy) => copy,
            Err(reason) => {
                cx.fail(reason);
                return;
            }
        };
        action.id = self.auto.fresh_id(&name);
        self.auto.sets.push(action);
        if let Err(reason) = self.try_save_auto(cx) {
            self.auto.sets.pop();
            cx.fail(reason);
            return;
        }
        self.auto.selected = self.auto.sets.len() - 1;
        self.auto.step = None;
        preview.saved = Some(tr!("auto-preview-saved", name = name));
    }

    pub(crate) fn apply_preview_action(&mut self, cx: &mut AppletContext<'_>, preview: &Preview) {
        let arena = &cx.world.arena;
        if !target(self, arena).is_ok_and(|(now, _)| now == preview.target) {
            cx.fail(tr!("auto-preview-stale"));
            return;
        }
        let plan = match Plan::compile(&preview.rows) {
            Ok(plan) => plan,
            Err(reason) => {
                cx.fail(reason);
                return;
            }
        };
        if let Some(book) = preview.batch.as_ref().filter(|book| book.enabled) {
            let label = tr!(
                "auto-book-label",
                name = preview.name.as_str(),
                count = book.count()
            );
            match book.prepare(arena, &plan, &label) {
                Ok((_, 0)) => cx.notify(tr!("auto-preview-unchanged")),
                Ok((edit, changed)) => {
                    if Self::apply(cx, edit) {
                        cx.notify(tr!(
                            "auto-book-done",
                            changed = changed,
                            count = book.count()
                        ));
                    }
                }
                Err(reason) => cx.fail(reason),
            }
            return;
        }
        let label = tr!("auto-preview-name", name = preview.name.as_str());
        let selection = self.doc().and_then(|doc| doc.selection.as_ref());
        let (edit, id) = match make_edit(arena, &preview.target, &plan, selection, &label) {
            Ok(Some(pair)) => pair,
            Ok(None) => {
                cx.notify(tr!("auto-preview-unchanged"));
                return;
            }
            Err(reason) => {
                cx.fail(reason);
                return;
            }
        };
        let recorded = cx.history.len();
        if Self::apply(cx, edit) && plan.duplicate {
            if let Some(doc) = self.doc_mut() {
                doc.layer = Some(id);
                doc.picked.clear();
                doc.mask_edit = false;
            }
            self.track_new_layers(cx, recorded);
        }
    }
}
