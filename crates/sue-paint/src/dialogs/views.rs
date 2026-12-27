//! Inspect a single 3D layer from four sides. All cameras are local to
//! this dialog. Only a reviewed frame becomes a layer edit.

use std::sync::Arc;

use egui::{TextureHandle, Ui};
use sue_core::txn::{ReplaceComponent, SetProperty};
use sue_core::{Arena, EntityId, RasterTile2D};
use sue_model::picture;
use sue_wm::{AppletContext, Theme};

use super::{Dialog, Footer, Outcome};
use crate::doc;
use crate::studio::SuePaint;
use crate::three::paint::{Reference, RenderSource};
use crate::three::{self, View3D};
use render::{Frame, Work};

mod controls;
mod layout;
mod render;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
struct Target {
    layer: EntityId,
    model: EntityId,
    picture: EntityId,
    revision: u64,
    original: View3D,
    time: Option<sue_core::Time>,
    size: [u32; 2],
}

impl Target {
    fn of(arena: &Arena, layer: EntityId) -> Option<Self> {
        let tile = doc::raster(arena, layer)?;
        Some(Self {
            layer,
            model: three::model_of(arena, layer)?,
            picture: picture::picture_of(arena, layer)?,
            revision: arena.revision(),
            original: View3D::of(arena.get_by_id(layer).ok()?),
            time: None,
            size: [tile.width(), tile.height()],
        })
    }

    fn valid(self, arena: &Arena, picture: Option<EntityId>, layer: Option<EntityId>) -> bool {
        self.revision == arena.revision()
            && layer == Some(self.layer)
            && picture == Some(self.picture)
            && three::scene::editable(arena, self.layer)
            && three::model_of(arena, self.layer) == Some(self.model)
    }

    fn edit(self, view: View3D, drawn: RasterTile2D) -> Option<doc::Edit> {
        if [drawn.width(), drawn.height()] != self.size || view == self.original {
            return None;
        }
        let label = tr!("views-3d-use");
        let mut edit = doc::Edit::new(&label);
        for ((_, old), (key, next)) in self.original.values().into_iter().zip(view.values()) {
            if old != next {
                edit = edit.then(SetProperty::new(self.layer, key, next));
            }
        }
        Some(edit.then(ReplaceComponent::new(self.layer, drawn, &label)))
    }
}

#[derive(Clone)]
struct Pane {
    preset: Option<usize>,
    view: View3D,
    shown: Option<Frame>,
    texture: Option<TextureHandle>,
}

impl Pane {
    fn new(preset: Option<usize>, original: View3D) -> Self {
        Self {
            preset,
            view: original,
            shown: None,
            texture: None,
        }
    }

    fn reset(&mut self, source: &Reference, target: Target) {
        let original = target.original;
        self.view = self
            .preset
            .map_or(original, |i| source.fit(original.preset(i), target.size));
    }

    fn label(&self) -> String {
        self.preset.map_or_else(
            || tr!("views-3d-current"),
            |i| crate::localize(three::CAMERAS[i].0),
        )
    }

    fn ready(&self) -> bool {
        self.shown
            .is_some_and(|frame| frame.view == self.view && !frame.quick)
    }
}

#[derive(Clone)]
pub(crate) struct Inspector {
    target: Target,
    panes: [Pane; 4],
    chosen: usize,
    expanded: bool,
    moving: bool,
    pinching: Option<usize>,
    readonly: Option<String>,
    error: Option<String>,
    source: Option<Arc<Reference>>,
    work: Option<Work>,
    applying: bool,
    result: Option<RasterTile2D>,
}

impl std::fmt::Debug for Inspector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inspector")
            .field("camera", &self.panes[self.chosen].view)
            .field("applying", &self.applying)
            .finish_non_exhaustive()
    }
}

impl Inspector {
    fn new(target: Target, readonly: Option<String>) -> Self {
        Self {
            target,
            panes: [None, Some(0), Some(3), Some(4)]
                .map(|preset| Pane::new(preset, target.original)),
            chosen: 0,
            expanded: false,
            moving: false,
            pinching: None,
            readonly,
            error: None,
            source: None,
            work: None,
            applying: false,
            result: None,
        }
    }

    fn prepared(&mut self, source: Arc<Reference>) {
        for pane in &mut self.panes {
            pane.reset(&source, self.target);
        }
        self.source = Some(source);
    }

    fn can_apply(&self) -> bool {
        let pane = &self.panes[self.chosen];
        !self.applying
            && self.readonly.is_none()
            && self.error.is_none()
            && self.source.is_some()
            && pane.ready()
            && pane.texture.is_some()
            && pane.view != self.target.original
    }

    pub(super) fn footer(&self) -> Footer {
        if self.readonly.is_some() || self.error.is_some() {
            return Footer::close();
        }
        Footer {
            accept: self.can_apply().then(|| tr!("views-3d-use")),
            cancel: Some(tr!("cancel")),
            ..Footer::default()
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let ready = self.can_apply();
        self.poll(ui.ctx());
        if self.result.is_some() {
            return Outcome::Ok;
        }
        if let Some(error) = &self.error {
            ui.label(error);
            return Outcome::Open;
        }
        let quick = self.controls(ui, theme);
        if self.panes.iter().all(|p| p.ready() && p.texture.is_some()) {
            crate::launchers::note_palette_mark(ui.ctx(), "views.ready", ui.min_rect().center());
        }
        if self.work.is_none() && !self.applying {
            self.schedule(quick);
        }
        if ready != self.can_apply() {
            // The host lays out the footer before drawing our body.
            ui.ctx().request_repaint();
        }
        if self.work.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(24));
        }
        Outcome::Open
    }
}

impl SuePaint {
    pub(crate) fn open_3d_views(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some(mut target) = self.layer().and_then(|layer| Target::of(arena, layer)) else {
            cx.fail(tr!("pick-a-3d-layer"));
            return;
        };
        target.time = self.camera_time_3d(arena, target.layer);
        if let Some(view) = self.view3d_now(arena, target.layer) {
            target.original = view;
        }
        let Ok(model) = arena.get_by_id(target.model) else {
            cx.fail(tr!("pick-a-3d-layer"));
            return;
        };
        if !RenderSource::within_budget(model, render::preview_size(target.size, true, false)) {
            cx.fail(tr!("views-3d-too-large"));
            return;
        }
        let Some(input) = RenderSource::capture(arena, model) else {
            cx.fail(tr!("cannot-draw-the-model"));
            return;
        };
        let readonly = if !three::scene::editable(arena, target.layer) {
            Some(tr!("views-3d-locked"))
        } else if !RenderSource::within_budget(model, target.size) {
            Some(tr!("views-3d-preview-only"))
        } else {
            None
        };
        let mut inspector = Inspector::new(target, readonly);
        inspector.work = Some(Work::prepare(input));
        self.dialog = Some(Dialog::Views(Box::new(inspector)));
    }

    pub(super) fn use_3d_camera(&mut self, cx: &mut AppletContext<'_>, mut inspector: Inspector) {
        // Check again when the final raster arrives. This covers locks,
        // edits to any painted material and switching the active layer.
        if !inspector
            .target
            .valid(&cx.world.arena, self.picture(), self.layer())
        {
            cx.fail(tr!("views-3d-stale"));
            return;
        }
        let view = inspector.panes[inspector.chosen].view;
        if let Some(time) = inspector.target.time
            && inspector.can_apply()
        {
            use crate::anim::motion;
            let key = motion::key_camera(
                &cx.world.arena,
                inspector.target.layer,
                time,
                &view,
                self.extras.world.shots.for_camera(inspector.target.layer),
            );
            Self::apply(cx, doc::Edit::new(tr!("views-3d-use")).then(key));
            return;
        }
        if let Some(drawn) = inspector.result.take() {
            if let Some(edit) = inspector.target.edit(view, drawn) {
                Self::apply(cx, edit);
            }
            return;
        }
        // A key press can share the last frame of a drag. In that case
        // stay open until the new camera has actually been shown.
        if inspector.can_apply()
            && let Some(source) = inspector.source.clone()
        {
            inspector.applying = true;
            inspector.work = Some(Work::camera(source, view, inspector.target.size));
        }
        self.dialog = Some(Dialog::Views(Box::new(inspector)));
    }
}
